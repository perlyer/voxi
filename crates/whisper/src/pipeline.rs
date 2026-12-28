use std::{
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc::{self, SyncSender, TrySendError},
        Arc,
    },
    thread::{self, JoinHandle},
};

use voxi_domain::{TrackRole, TranscriptTurn};

use crate::{
    assets::BackendMode,
    postprocess::{assemble_dialogue, clean_segment_text_with_options, default_speaker_label},
    server::{ServerError, WhisperServerManager},
    sherpa::{self, SherpaModelKind},
    universal::UniversalAsrManager,
    vad::{
        decode_flac_to_16k_mono, encode_wav_16k_mono, segment_speech, LiveVadTracker,
        SpeechSegment, VadConfig,
    },
};

const SHERPA_BATCH_SIZE: usize = 48;

fn format_vocabulary_prompt(vocab: &[String]) -> Option<String> {
    let items: Vec<&str> = vocab
        .iter()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .collect();
    if items.is_empty() {
        return None;
    }
    let joined: String = items.join(", ").chars().take(600).collect();
    Some(joined)
}

#[derive(Clone)]
pub enum TranscribeEngine {
    Universal {
        manager: UniversalAsrManager,
        model_path: PathBuf,
        backend: BackendMode,
        language: String,
    },
    Whisper {
        server_path: PathBuf,
        model_path: PathBuf,
        backend: BackendMode,
        language: String,
    },
    Sherpa {
        binary_path: PathBuf,
        model: SherpaModelKind,
        threads: usize,
    },
}

impl std::fmt::Debug for TranscribeEngine {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Universal {
                model_path,
                backend,
                language,
                ..
            } => f
                .debug_struct("Universal")
                .field("model_path", model_path)
                .field("backend", backend)
                .field("language", language)
                .finish(),
            Self::Whisper {
                server_path,
                model_path,
                backend,
                language,
            } => f
                .debug_struct("Whisper")
                .field("server_path", server_path)
                .field("model_path", model_path)
                .field("backend", backend)
                .field("language", language)
                .finish(),
            Self::Sherpa {
                binary_path,
                model,
                threads,
            } => f
                .debug_struct("Sherpa")
                .field("binary_path", binary_path)
                .field("model", model)
                .field("threads", threads)
                .finish(),
        }
    }
}

#[derive(Clone, Debug)]
pub struct TranscribeOptions {
    pub engine: TranscribeEngine,
    pub vocabulary: Vec<String>,
    pub remove_filler_words: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TranscriptionProgress {
    pub stage_label: String,
    pub completed_segments: u32,
    pub total_segments: u32,
}

#[derive(Debug)]
pub enum PipelineError {
    Io(std::io::Error),
    Server(ServerError),
}

impl std::fmt::Display for PipelineError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(err) => write!(f, "audio decode failed: {err}"),
            Self::Server(err) => write!(f, "{err}"),
        }
    }
}

impl std::error::Error for PipelineError {}

impl From<std::io::Error> for PipelineError {
    fn from(value: std::io::Error) -> Self {
        Self::Io(value)
    }
}

impl From<ServerError> for PipelineError {
    fn from(value: ServerError) -> Self {
        Self::Server(value)
    }
}

fn transcribe_single_segment(
    manager: &WhisperServerManager,
    options: &TranscribeOptions,
    track: TrackRole,
    speaker: &str,
    segment: &SpeechSegment,
) -> Result<Vec<TranscriptTurn>, PipelineError> {
    let seg_duration_ms = segment.end_ms.saturating_sub(segment.start_ms);
    let mut turns = Vec::new();
    match &options.engine {
        TranscribeEngine::Universal {
            manager: universal,
            model_path,
            backend,
            language,
        } => {
            let decoded = universal.transcribe_pcm_i16(
                model_path,
                *backend,
                &segment.pcm,
                language,
                &options.vocabulary,
            )?;
            for item in decoded {
                if let Some(text) = clean_segment_text_with_options(
                    &item.text,
                    &options.vocabulary,
                    options.remove_filler_words,
                ) {
                    let start_ms = segment.start_ms.saturating_add(item.start_ms);
                    let item_end = if item.end_ms == 0 && item.start_ms == 0 {
                        seg_duration_ms
                    } else {
                        item.end_ms
                    };
                    let end_ms = segment
                        .start_ms
                        .saturating_add(item_end)
                        .max(start_ms.saturating_add(100));
                    turns.push(TranscriptTurn {
                        start_ms,
                        end_ms,
                        speaker: speaker.to_owned(),
                        track,
                        text,
                    });
                }
            }
        }
        TranscribeEngine::Whisper {
            server_path,
            model_path,
            backend,
            language,
        } => {
            let wav = encode_wav_16k_mono(&segment.pcm);
            let prompt = format_vocabulary_prompt(&options.vocabulary);
            let decoded = manager.transcribe_wav_with_prompt(
                server_path,
                model_path,
                *backend,
                wav,
                language,
                prompt.as_deref(),
            )?;
            for item in decoded {
                if item.no_speech_prob > 0.8 {
                    continue;
                }
                if let Some(text) = clean_segment_text_with_options(
                    &item.text,
                    &options.vocabulary,
                    options.remove_filler_words,
                ) {
                    let start_ms = segment.start_ms.saturating_add(item.start_ms);
                    let item_end = if item.end_ms == 0 && item.start_ms == 0 {
                        seg_duration_ms
                    } else {
                        item.end_ms
                    };
                    let end_ms = segment
                        .start_ms
                        .saturating_add(item_end)
                        .max(start_ms.saturating_add(100));
                    turns.push(TranscriptTurn {
                        start_ms,
                        end_ms,
                        speaker: speaker.to_owned(),
                        track,
                        text,
                    });
                }
            }
        }
        TranscribeEngine::Sherpa {
            binary_path,
            model,
            threads,
        } => {
            let wav = encode_wav_16k_mono(&segment.pcm);
            let texts = sherpa::transcribe_wav_batch(binary_path, model, &[wav], *threads)?;
            if let Some(raw_text) = texts.into_iter().next() {
                if let Some(text) = clean_segment_text_with_options(
                    &raw_text,
                    &options.vocabulary,
                    options.remove_filler_words,
                ) {
                    turns.push(TranscriptTurn {
                        start_ms: segment.start_ms,
                        end_ms: segment.end_ms.max(segment.start_ms + 100),
                        speaker: speaker.to_owned(),
                        track,
                        text,
                    });
                }
            }
        }
    }
    Ok(turns)
}

fn transcribe_tagged_segments<F>(
    manager: &WhisperServerManager,
    work: Vec<(TrackRole, &str, SpeechSegment)>,
    options: &TranscribeOptions,
    stage_noun: &str,
    on_progress: &mut F,
) -> Result<Vec<TranscriptTurn>, PipelineError>
where
    F: FnMut(TranscriptionProgress),
{
    let total_segments = work.len() as u32;
    if total_segments == 0 {
        return Ok(Vec::new());
    }

    let mut raw_turns = Vec::new();
    let mut completed = 0_u32;

    match &options.engine {
        TranscribeEngine::Sherpa {
            binary_path,
            model,
            threads,
        } => {
            for batch in work.chunks(SHERPA_BATCH_SIZE) {
                on_progress(TranscriptionProgress {
                    stage_label: format!("Transcribing {stage_noun} (GigaAM)..."),
                    completed_segments: completed,
                    total_segments,
                });
                let wavs: Vec<Vec<u8>> = batch
                    .iter()
                    .map(|(_, _, seg)| encode_wav_16k_mono(&seg.pcm))
                    .collect();
                let texts = sherpa::transcribe_wav_batch(binary_path, model, &wavs, *threads)?;
                for ((track, speaker, segment), raw_text) in batch.iter().zip(texts) {
                    if let Some(text) = clean_segment_text_with_options(
                        &raw_text,
                        &options.vocabulary,
                        options.remove_filler_words,
                    ) {
                        raw_turns.push(TranscriptTurn {
                            start_ms: segment.start_ms,
                            end_ms: segment.end_ms.max(segment.start_ms + 100),
                            speaker: (*speaker).to_owned(),
                            track: *track,
                            text,
                        });
                    }
                }
                completed += batch.len() as u32;
            }
        }
        _ => {
            for (track, speaker, segment) in work {
                on_progress(TranscriptionProgress {
                    stage_label: format!("Transcribing {stage_noun}..."),
                    completed_segments: completed,
                    total_segments,
                });
                raw_turns.extend(transcribe_single_segment(
                    manager, options, track, speaker, &segment,
                )?);
                completed += 1;
            }
        }
    }

    on_progress(TranscriptionProgress {
        stage_label: "Finalizing transcript...".to_owned(),
        completed_segments: total_segments,
        total_segments,
    });

    Ok(assemble_dialogue(raw_turns))
}

/// Runs post-call VAD + local ASR transcription (`whisper-server` or `sherpa-onnx`) on `microphone.flac` and `system.flac`.
pub fn transcribe_dual_track_flac<F>(
    manager: &WhisperServerManager,
    mic_flac: &Path,
    sys_flac: &Path,
    options: &TranscribeOptions,
    mut on_progress: F,
) -> Result<Vec<TranscriptTurn>, PipelineError>
where
    F: FnMut(TranscriptionProgress),
{
    on_progress(TranscriptionProgress {
        stage_label: "Preparing audio...".to_owned(),
        completed_segments: 0,
        total_segments: 1,
    });

    let (mic_pcm, _) = decode_flac_to_16k_mono(mic_flac)?;
    let (sys_pcm, _) = decode_flac_to_16k_mono(sys_flac)?;

    let vad = VadConfig::default();
    let mic_segments = segment_speech(&mic_pcm, vad);
    let sys_segments = segment_speech(&sys_pcm, vad);
    drop(mic_pcm);
    drop(sys_pcm);

    let mut work: Vec<(TrackRole, &str, SpeechSegment)> = mic_segments
        .into_iter()
        .map(|s| {
            (
                TrackRole::Microphone,
                default_speaker_label(TrackRole::Microphone),
                s,
            )
        })
        .chain(sys_segments.into_iter().map(|s| {
            (
                TrackRole::System,
                default_speaker_label(TrackRole::System),
                s,
            )
        }))
        .collect();
    work.sort_by_key(|(_, _, seg)| seg.start_ms);

    transcribe_tagged_segments(manager, work, options, "speech", &mut on_progress)
}

/// Runs VAD + local ASR transcription on a single mono 16 kHz PCM stream (used for imported audio files).
pub fn transcribe_single_track_pcm<F>(
    manager: &WhisperServerManager,
    pcm_16k: &[i16],
    speaker_label: &str,
    options: &TranscribeOptions,
    mut on_progress: F,
) -> Result<Vec<TranscriptTurn>, PipelineError>
where
    F: FnMut(TranscriptionProgress),
{
    on_progress(TranscriptionProgress {
        stage_label: "Preparing audio...".to_owned(),
        completed_segments: 0,
        total_segments: 1,
    });

    let segments = segment_speech(pcm_16k, VadConfig::default());
    let work: Vec<(TrackRole, &str, SpeechSegment)> = segments
        .into_iter()
        .map(|s| (TrackRole::System, speaker_label, s))
        .collect();

    transcribe_tagged_segments(manager, work, options, "audio", &mut on_progress)
}

enum LiveMsg {
    Audio { track: TrackRole, samples: Vec<f32> },
    Finish,
}

/// Real-time background transcriber fed by non-blocking PCM frames during a call.
pub struct LiveTranscriber {
    tx: Option<SyncSender<LiveMsg>>,
    aborted: Arc<AtomicBool>,
    dropped_mic_samples: Arc<AtomicU64>,
    dropped_sys_samples: Arc<AtomicU64>,
    spawn_error: Option<String>,
    handle: Option<JoinHandle<Result<Vec<TranscriptTurn>, PipelineError>>>,
}

impl LiveTranscriber {
    pub fn start<F>(
        manager: WhisperServerManager,
        options: TranscribeOptions,
        mut on_turn: F,
    ) -> Self
    where
        F: FnMut(TranscriptTurn) + Send + 'static,
    {
        let (tx, rx) = mpsc::sync_channel::<LiveMsg>(512);
        let aborted = Arc::new(AtomicBool::new(false));
        let dropped_mic_samples = Arc::new(AtomicU64::new(0));
        let dropped_sys_samples = Arc::new(AtomicU64::new(0));

        let aborted_worker = Arc::clone(&aborted);
        let dropped_mic_worker = Arc::clone(&dropped_mic_samples);
        let dropped_sys_worker = Arc::clone(&dropped_sys_samples);

        let spawned = thread::Builder::new()
            .name("voxi-live-asr".to_owned())
            .spawn(move || -> Result<Vec<TranscriptTurn>, PipelineError> {
                let vad = VadConfig {
                    min_silence_ms: 600,
                    max_segment_ms: 15_000,
                    ..VadConfig::default()
                };
                let mut mic_vad = LiveVadTracker::new(vad);
                let mut sys_vad = LiveVadTracker::new(vad);
                let mut collected = Vec::new();
                let mut first_error: Option<PipelineError> = None;

                let mut process_segment =
                    |track: TrackRole, seg: SpeechSegment| match transcribe_single_segment(
                        &manager,
                        &options,
                        track,
                        default_speaker_label(track),
                        &seg,
                    ) {
                        Ok(turns) => {
                            for turn in turns {
                                on_turn(turn.clone());
                                collected.push(turn);
                            }
                        }
                        Err(err) => {
                            if first_error.is_none() {
                                first_error = Some(err);
                            }
                        }
                    };

                while let Ok(msg) = rx.recv() {
                    if aborted_worker.load(Ordering::Acquire) {
                        return Ok(assemble_dialogue(collected));
                    }
                    match msg {
                        LiveMsg::Audio { track, samples } => {
                            let (vad_tracker, dropped_counter, channels) = match track {
                                TrackRole::Microphone => (&mut mic_vad, &dropped_mic_worker, 1),
                                TrackRole::System => (&mut sys_vad, &dropped_sys_worker, 2),
                            };
                            let dropped = dropped_counter.swap(0, Ordering::AcqRel) as usize;
                            if dropped > 0 {
                                if let Some(flushed) =
                                    vad_tracker.advance_dropped_48k_pcm(dropped, channels)
                                {
                                    if aborted_worker.load(Ordering::Acquire) {
                                        return Ok(assemble_dialogue(collected));
                                    }
                                    process_segment(track, flushed);
                                }
                            }
                            let segments = vad_tracker.push_48k_pcm(&samples, channels);
                            for seg in segments {
                                if aborted_worker.load(Ordering::Acquire) {
                                    return Ok(assemble_dialogue(collected));
                                }
                                process_segment(track, seg);
                            }
                        }
                        LiveMsg::Finish => break,
                    }
                }

                if aborted_worker.load(Ordering::Acquire) {
                    return Ok(assemble_dialogue(collected));
                }

                for (track, opt) in [
                    (TrackRole::Microphone, mic_vad.flush()),
                    (TrackRole::System, sys_vad.flush()),
                ] {
                    if aborted_worker.load(Ordering::Acquire) {
                        break;
                    }
                    if let Some(seg) = opt {
                        process_segment(track, seg);
                    }
                }

                if collected.is_empty() {
                    if let Some(err) = first_error {
                        return Err(err);
                    }
                }
                Ok(assemble_dialogue(collected))
            });

        match spawned {
            Ok(handle) => Self {
                tx: Some(tx),
                aborted,
                dropped_mic_samples,
                dropped_sys_samples,
                spawn_error: None,
                handle: Some(handle),
            },
            Err(err) => Self {
                tx: None,
                aborted,
                dropped_mic_samples,
                dropped_sys_samples,
                spawn_error: Some(format!("spawn live asr thread: {err}")),
                handle: None,
            },
        }
    }

    pub fn try_push_audio(&self, track: TrackRole, samples: &[f32]) {
        let Some(tx) = self.tx.as_ref() else {
            return;
        };
        if let Err(TrySendError::Full(_)) = tx.try_send(LiveMsg::Audio {
            track,
            samples: samples.to_vec(),
        }) {
            let counter = match track {
                TrackRole::Microphone => &self.dropped_mic_samples,
                TrackRole::System => &self.dropped_sys_samples,
            };
            counter.fetch_add(samples.len() as u64, Ordering::Relaxed);
        }
    }

    pub fn finish(mut self) -> Result<Vec<TranscriptTurn>, PipelineError> {
        if let Some(err) = self.spawn_error.take() {
            return Err(ServerError::Spawn(err).into());
        }
        if let Some(tx) = self.tx.take() {
            let _ = tx.send(LiveMsg::Finish);
        }
        if let Some(handle) = self.handle.take() {
            return handle
                .join()
                .map_err(|_| ServerError::Http("live worker panicked".to_owned()))?;
        }
        Ok(Vec::new())
    }

    /// Signals the live worker to stop immediately without draining remaining segments.
    pub fn abort(mut self) {
        self.aborted.store(true, Ordering::Release);
        if let Some(tx) = self.tx.take() {
            let _ = tx.try_send(LiveMsg::Finish);
        }
        drop(self.handle.take());
    }
}

impl Drop for LiveTranscriber {
    fn drop(&mut self) {
        self.aborted.store(true, Ordering::Release);
        if let Some(tx) = self.tx.take() {
            let _ = tx.try_send(LiveMsg::Finish);
        }
        drop(self.handle.take());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn live_transcriber_surfaces_fatal_asr_error_when_zero_turns_produced() {
        let opts = TranscribeOptions {
            engine: TranscribeEngine::Whisper {
                server_path: PathBuf::from("/nonexistent/voxi-whisper-server-missing"),
                model_path: PathBuf::from("/nonexistent/voxi-model.bin"),
                backend: BackendMode::Cpu,
                language: "en".to_owned(),
            },
            vocabulary: Vec::new(),
            remove_filler_words: false,
        };
        let live = LiveTranscriber::start(WhisperServerManager::new(), opts, |_| {});
        // Push 0.5s active 48kHz mono speech + 0.7s silence to trigger one VAD segment.
        live.try_push_audio(TrackRole::Microphone, &vec![0.5_f32; 24_000]);
        live.try_push_audio(TrackRole::Microphone, &vec![0.0_f32; 33_600]);
        let res = live.finish();
        assert!(
            res.is_err(),
            "expected fatal ASR error to surface on finish"
        );
    }

    #[test]
    fn live_transcriber_drop_signals_worker_without_panicking() {
        let opts = TranscribeOptions {
            engine: TranscribeEngine::Whisper {
                server_path: PathBuf::from("/nonexistent/voxi-whisper-server-missing"),
                model_path: PathBuf::from("/nonexistent/voxi-model.bin"),
                backend: BackendMode::Cpu,
                language: "en".to_owned(),
            },
            vocabulary: Vec::new(),
            remove_filler_words: false,
        };
        let live = LiveTranscriber::start(WhisperServerManager::new(), opts, |_| {});
        drop(live);
    }
}
