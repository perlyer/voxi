use std::{
    f32::consts::PI,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, Instant},
};

use voxi_domain::{TrackRole, TranscriptTurn};

use crate::{
    process_utils::configure_sherpa_library_env,
    types::{DiarizationProvider, DiarizationScope},
    vad::encode_wav_16k_mono,
};

const EMB_DIM: usize = 16;
const SAMPLE_RATE: f32 = 16_000.0;
const DEFAULT_MERGE_THRESHOLD: f32 = 0.08;

#[derive(Clone, Debug)]
pub struct DiarizationOptions {
    pub enabled: bool,
    pub provider: DiarizationProvider,
    pub scope: DiarizationScope,
    pub min_speakers: usize,
    pub max_speakers: usize,
    pub threshold: f32,
    pub min_segment_ms: u64,
    pub sherpa_binary: Option<PathBuf>,
    pub segmentation_model: Option<PathBuf>,
    pub embedding_model: Option<PathBuf>,
    pub custom_dir: Option<PathBuf>,
    pub endpoint_url: Option<String>,
    pub api_key: Option<String>,
}

impl Default for DiarizationOptions {
    fn default() -> Self {
        Self {
            enabled: false,
            provider: DiarizationProvider::Builtin,
            scope: DiarizationScope::OtherOnly,
            min_speakers: 0,
            max_speakers: 4,
            threshold: DEFAULT_MERGE_THRESHOLD,
            min_segment_ms: 600,
            sherpa_binary: None,
            segmentation_model: None,
            embedding_model: None,
            custom_dir: None,
            endpoint_url: None,
            api_key: None,
        }
    }
}

pub fn is_allowed_diarization_url(url: &str, allow_local_http: bool) -> bool {
    let Ok(parsed) = reqwest::Url::parse(url.trim()) else {
        return false;
    };
    let scheme = parsed.scheme();
    if scheme == "https" {
        return parsed.host_str().is_some();
    }
    if scheme == "http" && allow_local_http {
        return matches!(
            parsed.host_str(),
            Some("127.0.0.1") | Some("localhost") | Some("[::1]") | Some("::1")
        );
    }
    false
}

#[derive(Clone, Debug)]
pub struct DiarizationSegment {
    pub start_ms: u64,
    pub end_ms: u64,
    pub pcm: Vec<i16>,
}

/// Computes a compact, deterministic 16-dimensional acoustic embedding for a 16 kHz mono segment:
/// [0] log RMS energy, [1] zero-crossing rate, [2] normalized pitch mean, [3] pitch std,
/// [4] spectral centroid, [5] spectral rolloff (85%), [6..16] 10 log-band energies (Goertzel).
pub fn compute_acoustic_embedding(pcm: &[i16]) -> Option<[f32; EMB_DIM]> {
    if pcm.len() < 1600 {
        return None;
    }
    let samples: Vec<f32> = pcm.iter().map(|&s| f32::from(s) / 32768.0).collect();
    let n = samples.len();

    let energy_sq: f32 = samples.iter().map(|s| s * s).sum::<f32>() / n as f32;
    let rms = energy_sq.sqrt();
    if rms < 1e-4 {
        return None;
    }
    let log_rms = (rms.max(1e-6).log10() + 4.0) / 4.0;

    let mut zc = 0usize;
    for w in samples.windows(2) {
        if (w[0] >= 0.0 && w[1] < 0.0) || (w[0] < 0.0 && w[1] >= 0.0) {
            zc += 1;
        }
    }
    let zcr = zc as f32 / (n - 1) as f32;

    // Frame-level autocorrelation pitch estimate (80–350 Hz).
    let frame_len = 512usize;
    let hop = 256usize;
    let min_lag = (SAMPLE_RATE / 350.0) as usize; // ~45
    let max_lag = (SAMPLE_RATE / 80.0) as usize; // ~200
    let mut pitches = Vec::new();
    let mut pos = 0usize;
    while pos + frame_len <= n && pitches.len() < 80 {
        let frame = &samples[pos..pos + frame_len];
        let e0: f32 = frame.iter().map(|x| x * x).sum();
        if e0 > 1e-4 {
            let mut best_corr = 0.0_f32;
            let mut best_lag = 0usize;
            for lag in min_lag..=max_lag.min(frame_len - 1) {
                let mut acc = 0.0_f32;
                let count = frame_len - lag;
                for i in 0..count {
                    acc += frame[i] * frame[i + lag];
                }
                let norm = acc / e0;
                if norm > best_corr {
                    best_corr = norm;
                    best_lag = lag;
                }
            }
            if best_corr > 0.35 && best_lag > 0 {
                pitches.push(SAMPLE_RATE / best_lag as f32);
            }
        }
        pos += hop;
    }

    let (pitch_mean, pitch_std) = if pitches.is_empty() {
        (0.0_f32, 0.0_f32)
    } else {
        let mean = pitches.iter().sum::<f32>() / pitches.len() as f32;
        let var = pitches
            .iter()
            .map(|p| {
                let d = p - mean;
                d * d
            })
            .sum::<f32>()
            / pitches.len() as f32;
        ((mean - 80.0) / 270.0, var.sqrt() / 120.0)
    };

    // 10-band log-spaced Goertzel magnitudes on Hann-windowed central slice (up to 4096 samples).
    const FREQS: [f32; 10] = [
        120.0, 210.0, 340.0, 520.0, 800.0, 1200.0, 1800.0, 2700.0, 4000.0, 5800.0,
    ];
    let slice_len = n.min(4096);
    let offset = (n - slice_len) / 2;
    let slice = &samples[offset..offset + slice_len];
    let mut bands = [0.0_f32; 10];
    let denom = (slice_len.saturating_sub(1)).max(1) as f32;
    for (b_idx, &freq) in FREQS.iter().enumerate() {
        let omega = 2.0 * PI * freq / SAMPLE_RATE;
        let coeff = 2.0 * omega.cos();
        let mut s_prev = 0.0_f32;
        let mut s_prev2 = 0.0_f32;
        for (i, &x) in slice.iter().enumerate() {
            let win = 0.5 - 0.5 * (2.0 * PI * i as f32 / denom).cos();
            let s = x * win + coeff * s_prev - s_prev2;
            s_prev2 = s_prev;
            s_prev = s;
        }
        let power = (s_prev2 * s_prev2 + s_prev * s_prev - coeff * s_prev * s_prev2).max(0.0);
        bands[b_idx] = (power.sqrt() / slice_len as f32).max(1e-6);
    }

    let total_band: f32 = bands.iter().sum::<f32>().max(1e-6);
    let centroid = FREQS
        .iter()
        .zip(bands.iter())
        .map(|(f, m)| f * m)
        .sum::<f32>()
        / (total_band * 5800.0);
    let mut cum = 0.0_f32;
    let mut rolloff = 1.0_f32;
    for (f, m) in FREQS.iter().zip(bands.iter()) {
        cum += *m;
        if cum >= 0.85 * total_band {
            rolloff = *f / 5800.0;
            break;
        }
    }

    let mut emb = [0.0_f32; EMB_DIM];
    emb[0] = log_rms;
    emb[1] = zcr * 4.0;
    emb[2] = pitch_mean * 2.5;
    emb[3] = pitch_std;
    emb[4] = centroid * 2.0;
    emb[5] = rolloff * 1.5;
    for (i, &m) in bands.iter().enumerate() {
        let rel = (m / total_band).max(1e-5).log10();
        emb[6 + i] = (rel + 5.0) / 5.0;
    }

    let norm = emb.iter().map(|v| v * v).sum::<f32>().sqrt();
    if norm <= 1e-6 {
        return None;
    }
    for v in &mut emb {
        *v /= norm;
    }
    Some(emb)
}

fn cosine_distance(a: &[f32; EMB_DIM], b: &[f32; EMB_DIM]) -> f32 {
    let dot: f32 = a.iter().zip(b.iter()).map(|(x, y)| x * y).sum();
    (1.0 - dot.clamp(-1.0, 1.0)).max(0.0)
}

fn average_embedding(embs: &[[f32; EMB_DIM]], members: &[usize]) -> [f32; EMB_DIM] {
    let mut out = [0.0_f32; EMB_DIM];
    for &idx in members {
        for (o, v) in out.iter_mut().zip(embs[idx].iter()) {
            *o += v;
        }
    }
    let norm = out.iter().map(|v| v * v).sum::<f32>().sqrt().max(1e-6);
    for v in &mut out {
        *v /= norm;
    }
    out
}

fn cluster_embeddings_core(embs: &[[f32; EMB_DIM]], max_speakers: usize) -> Vec<usize> {
    cluster_embeddings_with_params(embs, 0, max_speakers, DEFAULT_MERGE_THRESHOLD)
}

fn cluster_embeddings_with_params(
    embs: &[[f32; EMB_DIM]],
    min_speakers: usize,
    max_speakers: usize,
    merge_threshold: f32,
) -> Vec<usize> {
    let n = embs.len();
    if n <= 1 {
        return vec![0; n];
    }
    let max_k = max_speakers.clamp(2, 12).min(n);
    let min_k = if min_speakers >= 2 {
        min_speakers.min(max_k)
    } else {
        1
    };
    let threshold = merge_threshold.clamp(0.02, 0.40);
    let mut clusters: Vec<Vec<usize>> = (0..n).map(|i| vec![i]).collect();

    loop {
        if clusters.len() <= min_k {
            break;
        }
        let centroids: Vec<[f32; EMB_DIM]> = clusters
            .iter()
            .map(|members| average_embedding(embs, members))
            .collect();
        let mut best_dist = f32::MAX;
        let mut best_pair = (0usize, 1usize);
        for i in 0..centroids.len() {
            for j in (i + 1)..centroids.len() {
                let d = cosine_distance(&centroids[i], &centroids[j]);
                if d < best_dist {
                    best_dist = d;
                    best_pair = (i, j);
                }
            }
        }
        if clusters.len() <= max_k && best_dist > threshold {
            break;
        }
        let (a, b) = best_pair;
        let moved = clusters.remove(b);
        clusters[a].extend(moved);
    }

    // Order clusters by first chronological appearance.
    clusters.sort_by_key(|members| members.iter().copied().min().unwrap_or(0));

    let mut labels = vec![0usize; n];
    for (cluster_id, members) in clusters.iter().enumerate() {
        for &m in members {
            labels[m] = cluster_id;
        }
    }
    labels
}

/// Clusters precomputed 16-dim acoustic embeddings `(start_ms, end_ms, embedding)`
/// into speaker label spans (`<prefix> 1/2…`), returning `None` if fewer than 2 voices are found.
pub fn cluster_precomputed_embeddings(
    entries: &[(u64, u64, [f32; EMB_DIM])],
    max_speakers: usize,
    other_prefix: &str,
) -> Option<Vec<(u64, u64, String)>> {
    if entries.len() <= 1 {
        return None;
    }
    let embs: Vec<[f32; EMB_DIM]> = entries.iter().map(|(_, _, e)| *e).collect();
    let raw_labels = cluster_embeddings_core(&embs, max_speakers);
    let unique: std::collections::BTreeSet<usize> = raw_labels.iter().copied().collect();
    if unique.len() <= 1 {
        return None;
    }
    let map: std::collections::HashMap<usize, usize> = unique
        .into_iter()
        .enumerate()
        .map(|(rank, raw)| (raw, rank + 1))
        .collect();
    let prefix = if other_prefix.trim().is_empty() {
        "Speaker"
    } else {
        other_prefix.trim()
    };
    Some(
        entries
            .iter()
            .zip(raw_labels)
            .map(|((start_ms, end_ms, _), raw)| {
                (
                    *start_ms,
                    *end_ms,
                    format!("{prefix} {}", map.get(&raw).copied().unwrap_or(1)),
                )
            })
            .collect(),
    )
}

/// Clusters segments via agglomerative average-linkage cosine clustering.
/// Returns `cluster_id` per input segment (0-indexed). Returns all 0s if only 1 voice detected.
pub fn cluster_speaker_segments(
    segments: &[DiarizationSegment],
    max_speakers: usize,
) -> Vec<usize> {
    cluster_speaker_segments_with_params(segments, 0, max_speakers, DEFAULT_MERGE_THRESHOLD, 0)
}

pub fn cluster_speaker_segments_with_params(
    segments: &[DiarizationSegment],
    min_speakers: usize,
    max_speakers: usize,
    threshold: f32,
    min_segment_ms: u64,
) -> Vec<usize> {
    let n = segments.len();
    if n <= 1 {
        return vec![0; n];
    }
    let mut embs: Vec<[f32; EMB_DIM]> = Vec::with_capacity(n);
    let mut valid_indices: Vec<usize> = Vec::with_capacity(n);
    for (idx, seg) in segments.iter().enumerate() {
        let dur_ms = seg.end_ms.saturating_sub(seg.start_ms);
        if min_segment_ms > 0 && dur_ms < min_segment_ms {
            continue;
        }
        if let Some(emb) = compute_acoustic_embedding(&seg.pcm) {
            embs.push(emb);
            valid_indices.push(idx);
        }
    }
    if valid_indices.len() <= 1 {
        return vec![0; n];
    }
    let valid_labels = cluster_embeddings_with_params(&embs, min_speakers, max_speakers, threshold);
    let mut labels = vec![0usize; n];
    let mut is_valid = vec![false; n];
    for (pos, &orig_idx) in valid_indices.iter().enumerate() {
        labels[orig_idx] = valid_labels[pos];
        is_valid[orig_idx] = true;
    }
    // Assign short/invalid segments to the nearest labeled neighbor.
    for i in 0..n {
        if is_valid[i] {
            continue;
        }
        let mut nearest_label = 0usize;
        let mut best_gap = u64::MAX;
        for &vi in &valid_indices {
            let gap = if segments[i].start_ms >= segments[vi].end_ms {
                segments[i].start_ms - segments[vi].end_ms
            } else {
                segments[vi].start_ms.saturating_sub(segments[i].end_ms)
            };
            if gap < best_gap {
                best_gap = gap;
                nearest_label = labels[vi];
            }
        }
        labels[i] = nearest_label;
    }
    labels
}

fn assemble_wav_from_segments(segments: &[DiarizationSegment]) -> Option<Vec<u8>> {
    if segments.is_empty() {
        return None;
    }
    let total_ms = segments.iter().map(|s| s.end_ms).max().unwrap_or(0);
    let total_samples = ((total_ms as f64 * 16.0) as usize).min(16_000 * 60 * 60);
    if total_samples == 0 {
        return None;
    }
    let mut full_pcm = vec![0_i16; total_samples];
    for seg in segments {
        let start_idx = (seg.start_ms as f64 * 16.0) as usize;
        for (k, &s) in seg.pcm.iter().enumerate() {
            if let Some(dst) = full_pcm.get_mut(start_idx + k) {
                *dst = s;
            }
        }
    }
    Some(encode_wav_16k_mono(&full_pcm))
}

fn map_spans_to_segments(
    segments: &[DiarizationSegment],
    spans: &[(u64, u64, usize)],
) -> Vec<usize> {
    segments
        .iter()
        .map(|seg| {
            let mid = (seg.start_ms + seg.end_ms) / 2;
            spans
                .iter()
                .find(|(st, en, _)| mid >= *st && mid <= *en)
                .map(|(_, _, id)| *id)
                .unwrap_or(0)
        })
        .collect()
}

fn try_run_sherpa_diarization(
    opts: &DiarizationOptions,
    segments: &[DiarizationSegment],
) -> Option<Vec<usize>> {
    let bin_name = if cfg!(windows) {
        "sherpa-onnx-offline-speaker-diarization.exe"
    } else {
        "sherpa-onnx-offline-speaker-diarization"
    };
    let bin = opts
        .sherpa_binary
        .clone()
        .filter(|p| p.is_file())
        .or_else(|| {
            opts.custom_dir
                .as_ref()
                .map(|d| d.join(bin_name))
                .filter(|p| p.is_file())
        })?;
    let seg_model = opts
        .segmentation_model
        .clone()
        .filter(|p| p.is_file())
        .or_else(|| {
            opts.custom_dir
                .as_ref()
                .map(|d| d.join("segmentation.onnx"))
                .filter(|p| p.is_file())
        })?;
    let emb_model = opts
        .embedding_model
        .clone()
        .filter(|p| p.is_file())
        .or_else(|| {
            opts.custom_dir
                .as_ref()
                .map(|d| d.join("embedding.onnx"))
                .filter(|p| p.is_file())
        })?;
    let wav_bytes = assemble_wav_from_segments(segments)?;
    let tmp_dir = std::env::temp_dir().join(format!("voxi-diar-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&tmp_dir);
    let wav_path = tmp_dir.join("input.wav");
    if std::fs::write(&wav_path, wav_bytes).is_err() {
        let _ = std::fs::remove_dir_all(&tmp_dir);
        return None;
    }

    let mut cmd = Command::new(&bin);
    configure_sherpa_library_env(&mut cmd, &bin);
    cmd.arg(format!("--seg.pyannote.model={}", seg_model.display()))
        .arg(format!("--embedding.model={}", emb_model.display()));
    if opts.min_speakers >= 2 && opts.min_speakers == opts.max_speakers {
        cmd.arg(format!(
            "--clustering.num-clusters={}",
            opts.max_speakers.clamp(2, 12)
        ));
    } else {
        cmd.arg(format!(
            "--clustering.threshold={:.2}",
            (opts.threshold * 4.0).clamp(0.25, 1.50)
        ));
    }
    let mut child = cmd
        .arg(&wav_path)
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;

    let deadline = Instant::now() + Duration::from_secs(90);
    let output = loop {
        match child.try_wait() {
            Ok(Some(_)) => break child.wait_with_output().ok(),
            Ok(None) if Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(50));
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                break None;
            }
        }
    };
    let _ = std::fs::remove_dir_all(&tmp_dir);
    let out = output?;
    if !out.status.success() {
        return None;
    }
    let stdout = String::from_utf8_lossy(&out.stdout);
    let mut spans: Vec<(u64, u64, usize)> = Vec::new();
    for line in stdout.lines() {
        let parts: Vec<&str> = line.split_whitespace().collect();
        if parts.len() >= 4 && parts[1] == "--" {
            let s = parts[0].parse::<f64>().ok().map(|v| (v * 1000.0) as u64);
            let e = parts[2].parse::<f64>().ok().map(|v| (v * 1000.0) as u64);
            let spk = parts[3]
                .trim_start_matches("speaker_")
                .parse::<usize>()
                .ok();
            if let (Some(st), Some(en), Some(id)) = (s, e, spk) {
                spans.push((st, en, id));
            }
        }
    }
    if spans.is_empty() {
        return None;
    }
    Some(map_spans_to_segments(segments, &spans))
}

fn try_run_http_diarization(
    opts: &DiarizationOptions,
    segments: &[DiarizationSegment],
) -> Option<Vec<usize>> {
    let raw_url = opts.endpoint_url.as_deref()?.trim();
    let allow_local = opts.provider == DiarizationProvider::LocalHttp;
    if !is_allowed_diarization_url(raw_url, allow_local) {
        return None;
    }
    let wav_bytes = assemble_wav_from_segments(segments)?;
    let mut parsed_url = reqwest::Url::parse(raw_url).ok()?;
    {
        let mut q = parsed_url.query_pairs_mut();
        if opts.min_speakers > 0 {
            q.append_pair("min_speakers", &opts.min_speakers.to_string());
        }
        q.append_pair("max_speakers", &opts.max_speakers.clamp(2, 12).to_string());
        q.append_pair("threshold", &format!("{:.3}", opts.threshold));
    }
    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(90))
        .build()
        .ok()?;
    let mut req = client
        .post(parsed_url)
        .header("Content-Type", "audio/wav")
        .body(wav_bytes);
    if let Some(key) = opts
        .api_key
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        req = req.bearer_auth(key);
    }
    let resp = req.send().ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let val: serde_json::Value = resp.json().ok()?;
    let arr = val
        .get("segments")
        .and_then(|v| v.as_array())
        .or_else(|| val.as_array())?;
    let mut speaker_map: std::collections::HashMap<String, usize> =
        std::collections::HashMap::new();
    let mut spans: Vec<(u64, u64, usize)> = Vec::new();
    for item in arr {
        let start = item.get("start").and_then(|v| v.as_f64())?;
        let end = item.get("end").and_then(|v| v.as_f64())?;
        let speaker_str = item
            .get("speaker")
            .and_then(|v| {
                v.as_str()
                    .map(str::to_owned)
                    .or_else(|| v.as_u64().map(|n| n.to_string()))
            })
            .unwrap_or_else(|| "0".to_owned());
        let next_id = speaker_map.len();
        let id = *speaker_map.entry(speaker_str).or_insert(next_id);
        spans.push(((start * 1000.0) as u64, (end * 1000.0) as u64, id));
    }
    if spans.is_empty() {
        return None;
    }
    Some(map_spans_to_segments(segments, &spans))
}

fn try_run_custom_sherpa_diarization(
    dir: &Path,
    segments: &[DiarizationSegment],
    max_speakers: usize,
) -> Option<Vec<usize>> {
    let opts = DiarizationOptions {
        enabled: true,
        provider: DiarizationProvider::SherpaOnnx,
        max_speakers,
        custom_dir: Some(dir.to_path_buf()),
        ..DiarizationOptions::default()
    };
    try_run_sherpa_diarization(&opts, segments)
}

fn format_labels(raw_labels: Vec<usize>, other_prefix: &str) -> Option<Vec<String>> {
    let unique: std::collections::BTreeSet<usize> = raw_labels.iter().copied().collect();
    if unique.len() <= 1 {
        return None;
    }
    let map: std::collections::HashMap<usize, usize> = unique
        .into_iter()
        .enumerate()
        .map(|(rank, raw)| (raw, rank + 1))
        .collect();
    let prefix = if other_prefix.trim().is_empty() {
        "Speaker"
    } else {
        other_prefix.trim()
    };
    Some(
        raw_labels
            .into_iter()
            .map(|raw| format!("{prefix} {}", map.get(&raw).copied().unwrap_or(1)))
            .collect(),
    )
}

pub fn diarize_segments_with_options(
    segments: &[DiarizationSegment],
    opts: &DiarizationOptions,
    other_prefix: &str,
) -> Option<Vec<String>> {
    if !opts.enabled || segments.len() <= 1 {
        return None;
    }
    let raw_labels = match opts.provider {
        DiarizationProvider::Builtin => cluster_speaker_segments_with_params(
            segments,
            opts.min_speakers,
            opts.max_speakers,
            opts.threshold,
            opts.min_segment_ms,
        ),
        DiarizationProvider::SherpaOnnx => try_run_sherpa_diarization(opts, segments)
            .unwrap_or_else(|| {
                cluster_speaker_segments_with_params(
                    segments,
                    opts.min_speakers,
                    opts.max_speakers,
                    opts.threshold,
                    opts.min_segment_ms,
                )
            }),
        DiarizationProvider::LocalHttp | DiarizationProvider::Cloud => {
            try_run_http_diarization(opts, segments).unwrap_or_else(|| {
                cluster_speaker_segments_with_params(
                    segments,
                    opts.min_speakers,
                    opts.max_speakers,
                    opts.threshold,
                    opts.min_segment_ms,
                )
            })
        }
    };
    format_labels(raw_labels, other_prefix)
}

/// Assigns speaker labels (`<prefix> 1`, `<prefix> 2`, …) to `TrackRole::System` segments
/// when at least 2 distinct speakers are detected. Keeps original label if only 1 voice is found.
pub fn diarize_system_segments(
    segments: &[DiarizationSegment],
    max_speakers: usize,
    custom_diarization_dir: Option<&Path>,
    other_prefix: &str,
) -> Option<Vec<String>> {
    if segments.len() <= 1 {
        return None;
    }
    let raw_labels = custom_diarization_dir
        .and_then(|dir| try_run_custom_sherpa_diarization(dir, segments, max_speakers))
        .unwrap_or_else(|| cluster_speaker_segments(segments, max_speakers));

    let unique: std::collections::BTreeSet<usize> = raw_labels.iter().copied().collect();
    if unique.len() <= 1 {
        return None;
    }
    let map: std::collections::HashMap<usize, usize> = unique
        .into_iter()
        .enumerate()
        .map(|(rank, raw)| (raw, rank + 1))
        .collect();
    let prefix = if other_prefix.trim().is_empty() {
        "Speaker"
    } else {
        other_prefix.trim()
    };
    Some(
        raw_labels
            .into_iter()
            .map(|raw| format!("{prefix} {}", map.get(&raw).copied().unwrap_or(1)))
            .collect(),
    )
}

/// Applies diarized labels from `(start_ms, end_ms, label)` spans to `TrackRole::System` turns.
pub fn apply_system_speaker_labels(turns: &mut [TranscriptTurn], spans: &[(u64, u64, String)]) {
    if spans.is_empty() {
        return;
    }
    for turn in turns.iter_mut() {
        if turn.track != TrackRole::System {
            continue;
        }
        let mid = (turn.start_ms + turn.end_ms) / 2;
        if let Some((_, _, label)) = spans.iter().find(|(s, e, _)| mid >= *s && mid <= *e) {
            turn.speaker = label.clone();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn synth_voice(freq_hz: f32, duration_ms: u64, amp: f32) -> Vec<i16> {
        let len = (SAMPLE_RATE * duration_ms as f32 / 1000.0) as usize;
        (0..len)
            .map(|i| {
                let t = i as f32 / SAMPLE_RATE;
                let sig = (2.0 * PI * freq_hz * t).sin() * 0.65
                    + (2.0 * PI * (freq_hz * 2.0) * t).sin() * 0.25
                    + (2.0 * PI * (freq_hz * 3.0) * t).sin() * 0.1;
                (sig * amp * 20000.0).clamp(-32767.0, 32767.0) as i16
            })
            .collect()
    }

    #[test]
    fn clusters_two_distinct_synthetic_voices() {
        let segs = vec![
            DiarizationSegment {
                start_ms: 0,
                end_ms: 1000,
                pcm: synth_voice(115.0, 1000, 0.8),
            },
            DiarizationSegment {
                start_ms: 1500,
                end_ms: 2500,
                pcm: synth_voice(260.0, 1000, 0.8),
            },
            DiarizationSegment {
                start_ms: 3000,
                end_ms: 4000,
                pcm: synth_voice(118.0, 1000, 0.8),
            },
            DiarizationSegment {
                start_ms: 4500,
                end_ms: 5500,
                pcm: synth_voice(255.0, 1000, 0.8),
            },
        ];
        let labels = cluster_speaker_segments(&segs, 4);
        assert_eq!(labels.len(), 4);
        assert_eq!(labels[0], labels[2]);
        assert_eq!(labels[1], labels[3]);
        assert_ne!(labels[0], labels[1]);

        let named = diarize_system_segments(&segs, 4, None, "Speaker").unwrap();
        assert_eq!(named[0], "Speaker 1");
        assert_eq!(named[1], "Speaker 2");
        assert_eq!(named[2], "Speaker 1");
        assert_eq!(named[3], "Speaker 2");
    }

    #[test]
    fn keeps_single_speaker_label_when_voices_match() {
        let segs = vec![
            DiarizationSegment {
                start_ms: 0,
                end_ms: 1000,
                pcm: synth_voice(140.0, 1000, 0.8),
            },
            DiarizationSegment {
                start_ms: 1500,
                end_ms: 2500,
                pcm: synth_voice(141.0, 1000, 0.8),
            },
        ];
        assert!(diarize_system_segments(&segs, 4, None, "Speaker").is_none());
    }

    #[test]
    fn respects_min_segment_ms_and_url_allowlist() {
        let segs = vec![
            DiarizationSegment {
                start_ms: 0,
                end_ms: 1200,
                pcm: synth_voice(115.0, 1200, 0.8),
            },
            DiarizationSegment {
                start_ms: 1300,
                end_ms: 1550,
                pcm: synth_voice(260.0, 250, 0.8),
            },
            DiarizationSegment {
                start_ms: 2000,
                end_ms: 3200,
                pcm: synth_voice(260.0, 1200, 0.8),
            },
        ];
        let labels = cluster_speaker_segments_with_params(&segs, 0, 4, 0.08, 600);
        assert_ne!(labels[0], labels[2]);
        assert_eq!(labels[1], labels[0]);

        let opts = DiarizationOptions {
            enabled: true,
            provider: DiarizationProvider::Builtin,
            scope: DiarizationScope::OtherOnly,
            min_speakers: 2,
            max_speakers: 2,
            threshold: 0.40,
            min_segment_ms: 600,
            ..DiarizationOptions::default()
        };
        let named = diarize_segments_with_options(&segs, &opts, "Speaker").unwrap();
        assert_eq!(named[0], "Speaker 1");
        assert_eq!(named[2], "Speaker 2");

        assert!(is_allowed_diarization_url(
            "https://api.pyannote.ai/v1/diarize",
            false
        ));
        assert!(!is_allowed_diarization_url(
            "http://example.com/diarize",
            true
        ));
        assert!(is_allowed_diarization_url(
            "http://127.0.0.1:8080/diarize",
            true
        ));
        assert!(!is_allowed_diarization_url(
            "http://127.0.0.1:8080/diarize",
            false
        ));
    }
}
