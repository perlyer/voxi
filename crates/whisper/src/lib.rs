pub mod aec;
pub mod assets;
pub mod audio_import;
pub mod diarization;
pub mod pipeline;
pub mod postprocess;
pub mod process_utils;
pub mod server;
pub mod sherpa;
pub mod types;
pub mod universal;
pub mod vad;

pub use aec::{estimate_echo_lag, suppress_echo_nlms};
pub use assets::{
    find_diarization_model, path_size_bytes, AsrEngine, AssetError, BackendMode,
    DiarizationModelKind, DiarizationModelSpec, DiarizationProvider, DiarizationScope,
    DownloadProgress, ModelFileSpec, ModelId, ModelSpec, PreflightIssue, PreflightReport,
    SherpaEngineAsset, WhisperAssets, WindowsEngineKind, DIARIZATION_MODELS,
};
pub use audio_import::{decode_audio_file, write_mono_48k_flac, DecodedAudioImport};
pub use diarization::{
    apply_system_speaker_labels, cluster_precomputed_embeddings, cluster_speaker_segments,
    cluster_speaker_segments_with_params, compute_acoustic_embedding,
    diarize_segments_with_options, diarize_system_segments, is_allowed_diarization_url,
    DiarizationOptions, DiarizationSegment,
};
pub use pipeline::{
    transcribe_dual_track_flac, transcribe_single_track_pcm, LiveTranscriber, PipelineError,
    TranscribeEngine, TranscribeOptions, TranscriptionProgress,
};
pub use postprocess::{
    apply_vocabulary, assemble_dialogue, clean_segment_text, clean_segment_text_with_options,
    deduplicate_echo_bleed, default_speaker_label, format_timestamp_mm_ss, is_hallucination,
    remove_filler_words, render_json, render_markdown, strip_non_speech_tags,
};
pub use process_utils::{pick_free_port, read_log_tail};
pub use server::{RawWhisperSegment, ServerError, WhisperServer, WhisperServerManager};
pub use sherpa::{configure_sherpa_library_env, parse_sherpa_stdout, SherpaModelKind};
pub use universal::{is_valid_gguf_file, UniversalAsrManager};
pub use vad::{
    decode_flac_to_16k_mono, downsample_48k_to_16k_mono, downsample_i16_48k_to_16k_mono,
    encode_wav_16k_mono, segment_speech, LiveVadTracker, SpeechSegment, VadConfig,
};
