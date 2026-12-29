use std::{
    f32::consts::PI,
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::atomic::{AtomicU64, Ordering},
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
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
const INTER_SEGMENT_PAD_SAMPLES: usize = 3_200; // 200 ms @ 16 kHz
const MAX_COMPACT_DIARIZATION_SAMPLES: usize = 16_000 * 60 * 60 * 6; // 6 hours of voiced audio
const MAX_DIARIZATION_STDOUT_BYTES: usize = 8 * 1024 * 1024; // 8 MiB
const MAX_HTTP_DIARIZATION_RESPONSE_BYTES: usize = 16 * 1024 * 1024; // 16 MiB

static DIAR_TEMP_SEQ: AtomicU64 = AtomicU64::new(1);

struct DiarTempDirGuard {
    path: PathBuf,
}

impl DiarTempDirGuard {
    fn create() -> std::io::Result<Self> {
        let base = std::env::temp_dir();
        let pid = std::process::id();
        for _ in 0..32 {
            let nanos = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0);
            let seq = DIAR_TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
            let dir = base.join(format!("voxi-diar-{pid}-{nanos:x}-{seq}"));
            let mut builder = fs::DirBuilder::new();
            builder.recursive(false);
            #[cfg(unix)]
            {
                use std::os::unix::fs::DirBuilderExt;
                builder.mode(0o700);
            }
            match builder.create(&dir) {
                Ok(()) => return Ok(Self { path: dir }),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(e),
            }
        }
        Err(std::io::Error::new(
            std::io::ErrorKind::AlreadyExists,
            "failed to create private diarization temp dir",
        ))
    }

    fn write_private_file(&self, name: &str, bytes: &[u8]) -> std::io::Result<PathBuf> {
        let path = self.path.join(name);
        let mut opts = fs::OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        let mut file = opts.open(&path)?;
        file.write_all(bytes)?;
        Ok(path)
    }
}

impl Drop for DiarTempDirGuard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

struct CompactedDiarizationAudio {
    wav_bytes: Vec<u8>,
    /// `(compact_start_ms, compact_end_ms)` for each input segment in original order.
    segment_windows: Vec<(u64, u64)>,
}

fn assemble_compact_wav_from_segments(
    segments: &[DiarizationSegment],
) -> Option<CompactedDiarizationAudio> {
    if segments.is_empty() {
        return None;
    }
    let estimated: usize = segments
        .iter()
        .map(|s| s.pcm.len().saturating_add(INTER_SEGMENT_PAD_SAMPLES))
        .sum::<usize>()
        .min(MAX_COMPACT_DIARIZATION_SAMPLES);
    let mut compact_pcm: Vec<i16> = Vec::with_capacity(estimated);
    let mut segment_windows: Vec<(u64, u64)> = Vec::with_capacity(segments.len());

    for seg in segments {
        if !compact_pcm.is_empty() {
            let pad = INTER_SEGMENT_PAD_SAMPLES
                .min(MAX_COMPACT_DIARIZATION_SAMPLES.saturating_sub(compact_pcm.len()));
            compact_pcm.resize(compact_pcm.len() + pad, 0);
        }
        let start_sample = compact_pcm.len();
        let remaining = MAX_COMPACT_DIARIZATION_SAMPLES.saturating_sub(start_sample);
        let take = seg.pcm.len().min(remaining);
        compact_pcm.extend_from_slice(&seg.pcm[..take]);
        let end_sample = compact_pcm.len();
        let start_ms = (start_sample as u64).saturating_mul(1_000) / 16_000;
        let end_ms = (end_sample as u64).saturating_mul(1_000) / 16_000;
        segment_windows.push((start_ms, end_ms));
    }

    if compact_pcm.is_empty() {
        return None;
    }
    Some(CompactedDiarizationAudio {
        wav_bytes: encode_wav_16k_mono(&compact_pcm),
        segment_windows,
    })
}

fn map_spans_to_windows(segment_windows: &[(u64, u64)], spans: &[(u64, u64, usize)]) -> Vec<usize> {
    segment_windows
        .iter()
        .map(|&(win_start, win_end)| {
            let mut overlap_by_speaker: std::collections::HashMap<usize, u64> =
                std::collections::HashMap::new();
            for &(st, en, id) in spans {
                let ov = win_end.min(en).saturating_sub(win_start.max(st));
                if ov > 0 {
                    *overlap_by_speaker.entry(id).or_insert(0) += ov;
                }
            }
            if let Some((best_id, _)) = overlap_by_speaker
                .into_iter()
                .max_by(|(id_a, ov_a), (id_b, ov_b)| ov_a.cmp(ov_b).then_with(|| id_b.cmp(id_a)))
            {
                return best_id;
            }
            let mid = win_start.saturating_add(win_end.saturating_sub(win_start) / 2);
            spans
                .iter()
                .find(|(st, en, _)| mid >= *st && mid <= *en)
                .map(|(_, _, id)| *id)
                .unwrap_or(0)
        })
        .collect()
}

fn run_diarization_child_with_timeout(
    mut child: std::process::Child,
    timeout: Duration,
) -> Option<Vec<u8>> {
    let stdout_pipe = child.stdout.take()?;
    let reader = thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = stdout_pipe
            .take(MAX_DIARIZATION_STDOUT_BYTES as u64)
            .read_to_end(&mut buf);
        buf
    });

    let deadline = Instant::now() + timeout;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                let bytes = reader.join().unwrap_or_default();
                return status.success().then_some(bytes);
            }
            Ok(None) if Instant::now() < deadline => {
                thread::sleep(Duration::from_millis(25));
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                drop(reader);
                return None;
            }
        }
    }
}

fn read_bounded_json_value<R: Read>(reader: R, max_bytes: usize) -> Option<serde_json::Value> {
    let mut buf = Vec::new();
    let limit = (max_bytes as u64).saturating_add(1);
    reader.take(limit).read_to_end(&mut buf).ok()?;
    if buf.len() > max_bytes {
        return None;
    }
    serde_json::from_slice(&buf).ok()
}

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
    let compact = assemble_compact_wav_from_segments(segments)?;
    let tmp_dir = DiarTempDirGuard::create().ok()?;
    let wav_path = tmp_dir
        .write_private_file("input.wav", &compact.wav_bytes)
        .ok()?;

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
    let child = cmd
        .arg(&wav_path)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;

    let stdout_bytes = run_diarization_child_with_timeout(child, Duration::from_secs(90))?;
    drop(tmp_dir);

    let stdout = String::from_utf8_lossy(&stdout_bytes);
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
    Some(map_spans_to_windows(&compact.segment_windows, &spans))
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
    let compact = assemble_compact_wav_from_segments(segments)?;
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
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .ok()?;
    let mut req = client
        .post(parsed_url)
        .header("Content-Type", "audio/wav")
        .body(compact.wav_bytes);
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
    let val = read_bounded_json_value(resp, MAX_HTTP_DIARIZATION_RESPONSE_BYTES)?;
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
    Some(map_spans_to_windows(&compact.segment_windows, &spans))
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

    #[test]
    fn compact_wav_assembly_preserves_segments_beyond_60_minutes() {
        let segs = vec![
            DiarizationSegment {
                start_ms: 1_000,
                end_ms: 2_000,
                pcm: synth_voice(120.0, 1000, 0.7),
            },
            // 75 minutes into the call (4,500,000 ms > 60-minute legacy cap).
            DiarizationSegment {
                start_ms: 4_500_000,
                end_ms: 4_501_000,
                pcm: synth_voice(250.0, 1000, 0.7),
            },
            // 130 minutes into the call.
            DiarizationSegment {
                start_ms: 7_800_000,
                end_ms: 7_801_000,
                pcm: synth_voice(125.0, 1000, 0.7),
            },
        ];

        let compact = assemble_compact_wav_from_segments(&segs).unwrap();
        assert_eq!(compact.segment_windows.len(), 3);
        // Compact WAV is ~3.4s instead of a >200 MB sparse 130-minute WAV.
        assert!(compact.wav_bytes.len() < 200_000);
        assert_eq!(compact.segment_windows[0], (0, 1_000));
        assert_eq!(compact.segment_windows[1], (1_200, 2_200));
        assert_eq!(compact.segment_windows[2], (2_400, 3_400));

        // Simulate diarizer output spans in compact WAV timeline coordinates.
        let spans = vec![(0, 1_000, 0), (1_200, 2_200, 1), (2_400, 3_400, 0)];
        let mapped = map_spans_to_windows(&compact.segment_windows, &spans);
        assert_eq!(mapped, vec![0, 1, 0]);
    }

    #[cfg(unix)]
    #[test]
    fn diar_temp_dir_guard_enforces_private_perms_and_cleans_up_on_drop() {
        use std::os::unix::fs::PermissionsExt;

        let (dir_path, file_path) = {
            let guard1 = DiarTempDirGuard::create().unwrap();
            let guard2 = DiarTempDirGuard::create().unwrap();
            assert_ne!(guard1.path, guard2.path);

            let dir_mode = fs::symlink_metadata(&guard1.path)
                .unwrap()
                .permissions()
                .mode()
                & 0o777;
            assert_eq!(dir_mode, 0o700);

            let wav = guard1.write_private_file("input.wav", b"RIFF").unwrap();
            let file_mode = fs::symlink_metadata(&wav).unwrap().permissions().mode() & 0o777;
            assert_eq!(file_mode, 0o600);
            (guard1.path.clone(), wav)
        };
        assert!(!file_path.exists());
        assert!(!dir_path.exists());
    }

    #[cfg(unix)]
    #[test]
    fn run_diarization_child_drains_large_stdout_without_deadlock_and_kills_slow_child() {
        // Emit 256 KiB (> macOS 16 KiB and Linux 64 KiB pipe buffers) to prove no stdout deadlock.
        let chatty = Command::new("sh")
            .args(["-c", "head -c 262144 /dev/zero | tr '\\0' 'a'"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let out = run_diarization_child_with_timeout(chatty, Duration::from_secs(5)).unwrap();
        assert_eq!(out.len(), 262_144);

        let slow = Command::new("sh")
            .args(["-c", "exec sleep 10"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let started = Instant::now();
        assert!(run_diarization_child_with_timeout(slow, Duration::from_millis(120)).is_none());
        assert!(started.elapsed() < Duration::from_secs(2));
    }

    #[test]
    fn read_bounded_json_value_rejects_oversized_response() {
        let valid = br#"{"segments":[{"start":0.0,"end":1.0,"speaker":"A"}]}"#;
        let parsed = read_bounded_json_value(&valid[..], 1024).unwrap();
        assert!(parsed.get("segments").is_some());

        // Exceeds cap -> rejected cleanly.
        assert!(read_bounded_json_value(&valid[..], 16).is_none());
    }
}
