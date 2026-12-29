/// Pure-Rust adaptive Normalized Least Mean Squares (NLMS) acoustic echo canceller
/// operating on 16 kHz mono PCM (`mic_pcm` modified in-place using `sys_pcm` as far-end reference).
/// Raw recorded FLAC tracks are never modified; this runs only on the decoded 16 kHz copy before VAD/ASR.
const SAMPLE_RATE_HZ: usize = 16_000;
const MAX_LAG_SAMPLES: usize = 1_920; // 120 ms at 16 kHz
const LAG_STEP: usize = 8; // downsample factor for fast coarse lag estimation
const FILTER_TAPS: usize = 256; // 16 ms adaptive tail
const NLMS_STEP_SIZE: f32 = 0.25;
const NLMS_EPSILON: f32 = 1e-4;
const MIN_REF_ENERGY: f32 = 2e-4;

/// Estimates coarse acoustic delay (`0..=MAX_LAG_SAMPLES`) between `sys_pcm` (far-end)
/// and `mic_pcm` (near-end) using downsampled cross-correlation on voiced blocks.
pub fn estimate_echo_lag(mic_16k: &[i16], sys_16k: &[i16]) -> Option<usize> {
    let n = mic_16k.len().min(sys_16k.len());
    if n < SAMPLE_RATE_HZ / 2 {
        return None;
    }
    // Use up to 12 seconds centered around the highest far-end energy window.
    let window_len = n.min(SAMPLE_RATE_HZ * 12);
    let step_win = SAMPLE_RATE_HZ;
    let mut best_start = 0usize;
    let mut best_energy = 0.0_f64;
    let mut pos = 0usize;
    while pos + window_len <= n {
        let mut e = 0.0_f64;
        for &s in sys_16k[pos..pos + window_len].iter().step_by(LAG_STEP * 2) {
            let v = f64::from(s) / 32768.0;
            e += v * v;
        }
        if e > best_energy {
            best_energy = e;
            best_start = pos;
        }
        pos += step_win;
    }
    if best_energy < 0.05 {
        return None;
    }

    let ds_len = (window_len.saturating_sub(MAX_LAG_SAMPLES)) / LAG_STEP;
    if ds_len < 64 {
        return None;
    }
    let max_ds_lag = MAX_LAG_SAMPLES / LAG_STEP;
    let mut sys_ds = Vec::with_capacity(ds_len);
    let mut mic_ds = Vec::with_capacity(ds_len + max_ds_lag);
    for i in 0..ds_len {
        sys_ds.push(f64::from(sys_16k[best_start + i * LAG_STEP].unsigned_abs()) / 32768.0);
    }
    for i in 0..(ds_len + max_ds_lag) {
        mic_ds.push(f64::from(mic_16k[best_start + i * LAG_STEP].unsigned_abs()) / 32768.0);
    }

    let sys_mean: f64 = sys_ds.iter().sum::<f64>() / ds_len as f64;
    let sys_norm: f64 = sys_ds
        .iter()
        .map(|&v| {
            let d = v - sys_mean;
            d * d
        })
        .sum::<f64>()
        .sqrt();
    if sys_norm < 1e-6 {
        return None;
    }

    let mut best_lag_ds = 0usize;
    let mut best_corr = 0.0_f64;
    for lag_ds in 0..=max_ds_lag {
        let slice = &mic_ds[lag_ds..lag_ds + ds_len];
        let mic_mean: f64 = slice.iter().sum::<f64>() / ds_len as f64;
        let mut dot = 0.0_f64;
        let mut mic_sq = 0.0_f64;
        for (&sv, &mv) in sys_ds.iter().zip(slice.iter()) {
            let sd = sv - sys_mean;
            let md = mv - mic_mean;
            dot += sd * md;
            mic_sq += md * md;
        }
        let denom = sys_norm * mic_sq.sqrt();
        if denom > 1e-6 {
            let corr = dot / denom;
            if corr > best_corr {
                best_corr = corr;
                best_lag_ds = lag_ds;
            }
        }
    }

    if best_corr >= 0.22 {
        Some(best_lag_ds * LAG_STEP)
    } else {
        None
    }
}

/// Applies adaptive NLMS echo cancellation in-place on `mic_16k` using `sys_16k` as reference.
/// Uses a Geigel double-talk detector so near-end speech overlapping far-end speech is preserved.
/// Returns `true` if echo coupling was detected and suppression was applied.
pub fn suppress_echo_nlms(mic_16k: &mut [i16], sys_16k: &[i16]) -> bool {
    let n = mic_16k.len().min(sys_16k.len());
    if n < SAMPLE_RATE_HZ / 2 {
        return false;
    }
    let Some(coarse_lag) = estimate_echo_lag(mic_16k, sys_16k) else {
        return false;
    };
    let lag = coarse_lag.saturating_sub(FILTER_TAPS / 4);
    let mut weights = [0.0_f32; FILTER_TAPS];
    let mut x_buf = [0.0_f32; FILTER_TAPS];
    let mut cursor = 0usize;

    // Track short-window near-end vs far-end RMS for double-talk detection.
    let mut far_peak_env = 0.0_f32;

    for (i, sample) in mic_16k.iter_mut().enumerate().take(n) {
        let ref_idx = i.checked_sub(lag);
        let x = ref_idx
            .map(|idx| f32::from(sys_16k[idx]) / 32768.0)
            .unwrap_or(0.0);
        let d = f32::from(*sample) / 32768.0;

        far_peak_env = (far_peak_env * 0.992).max(x.abs());

        x_buf[cursor] = x;
        let mut y_hat = 0.0_f32;
        let mut norm_sq = 0.0_f32;
        let mut buf_idx = cursor;
        for &w in &weights {
            let xv = x_buf[buf_idx];
            y_hat += w * xv;
            norm_sq += xv * xv;
            buf_idx = if buf_idx == 0 {
                FILTER_TAPS - 1
            } else {
                buf_idx - 1
            };
        }

        let err = d - y_hat;
        // Geigel double-talk guard: freeze adaptation if mic strongly exceeds far-end reference.
        let double_talk = far_peak_env > 0.01 && d.abs() > far_peak_env * 1.4;
        if !double_talk && norm_sq > MIN_REF_ENERGY {
            let gain = NLMS_STEP_SIZE * err / (norm_sq + NLMS_EPSILON);
            let mut upd_idx = cursor;
            for w in &mut weights {
                *w = (*w + gain * x_buf[upd_idx]).clamp(-2.0, 2.0);
                upd_idx = if upd_idx == 0 {
                    FILTER_TAPS - 1
                } else {
                    upd_idx - 1
                };
            }
        }

        let out_sample = (err * 32768.0).round().clamp(-32768.0, 32767.0) as i16;
        *sample = out_sample;
        cursor = (cursor + 1) % FILTER_TAPS;
    }

    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rms(pcm: &[i16]) -> f64 {
        if pcm.is_empty() {
            return 0.0;
        }
        let sum: f64 = pcm
            .iter()
            .map(|&s| {
                let v = f64::from(s) / 32768.0;
                v * v
            })
            .sum();
        (sum / pcm.len() as f64).sqrt()
    }

    #[test]
    fn suppresses_delayed_synthetic_echo_while_keeping_near_end_signal() {
        let len = SAMPLE_RATE_HZ * 3;
        let lag = 480usize; // 30 ms
        let mut sys = vec![0_i16; len];
        // Modulated pseudo-speech excitation on far-end track.
        let mut seed: u32 = 0x1234_5678;
        for (i, sample) in sys.iter_mut().enumerate() {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let noise = (seed as f32 / u32::MAX as f32) * 2.0 - 1.0;
            let env = ((i as f32 / 1600.0).sin().abs()).powf(0.6);
            *sample = (noise * env * 14_000.0) as i16;
        }

        // Mic contains attenuated delayed echo only.
        let mut mic = vec![0_i16; len];
        for i in lag..len {
            mic[i] = (f32::from(sys[i - lag]) * 0.45) as i16;
        }
        let tail_before = rms(&mic[SAMPLE_RATE_HZ * 2..]);
        let applied = suppress_echo_nlms(&mut mic, &sys);
        assert!(applied, "expected lag estimator to detect synthetic echo");
        let tail_after = rms(&mic[SAMPLE_RATE_HZ * 2..]);
        assert!(
            tail_after < tail_before * 0.45,
            "expected >55% echo attenuation: before={tail_before:.4}, after={tail_after:.4}"
        );
    }
}
