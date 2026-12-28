use std::collections::VecDeque;

pub const LUMA_W: usize = 320;
pub const LUMA_H: usize = 180;
pub const TILE_COLS: usize = 16;
pub const TILE_ROWS: usize = 9;
pub const TOTAL_TILES: usize = TILE_COLS * TILE_ROWS;
pub const TILE_W: usize = LUMA_W / TILE_COLS; // 20
pub const TILE_H: usize = LUMA_H / TILE_ROWS; // 20
const TILE_DIRTY_MAD_THRESHOLD: u32 = 12;
const CHANGE_DIRTY_TILES_THRESHOLD: u16 = 6;
const SETTLE_DIRTY_TILES_THRESHOLD: u16 = 3;
const DHASH_CHANGE_HAMMING_THRESHOLD: u32 = 6;
const DHASH_REVISIT_HAMMING_THRESHOLD: u32 = 2;
const SETTLE_REQUIRED_TICKS: u8 = 2;
const SETTLE_MAX_MS: u64 = 4_000;
const LRU_CAPACITY: usize = 32;

/// Downscales an RGBA8 frame directly to a 320x180 8-bit luma buffer (57.6 KB).
pub fn downscale_luma_320x180(rgba: &[u8], width: u32, height: u32) -> Vec<u8> {
    let mut out = vec![0u8; LUMA_W * LUMA_H];
    let Some(expected) = (width as usize)
        .checked_mul(height as usize)
        .and_then(|n| n.checked_mul(4))
    else {
        return out;
    };
    if width == 0 || height == 0 || rgba.len() < expected {
        return out;
    }
    let w = width as usize;
    let h = height as usize;
    for dy in 0..LUMA_H {
        let sy = (dy * h) / LUMA_H;
        let row_offset = sy * w * 4;
        let out_row = dy * LUMA_W;
        for dx in 0..LUMA_W {
            let sx = (dx * w) / LUMA_W;
            let px = row_offset + sx * 4;
            let r = u32::from(rgba[px]);
            let g = u32::from(rgba[px + 1]);
            let b = u32::from(rgba[px + 2]);
            // BT.601 integer luma approximation
            out[out_row + dx] = ((77 * r + 150 * g + 29 * b) >> 8) as u8;
        }
    }
    out
}

/// Computes a 64-bit horizontal difference hash (dHash) from a 320x180 luma buffer.
pub fn compute_dhash64(luma: &[u8]) -> u64 {
    if luma.len() < LUMA_W * LUMA_H {
        return 0;
    }
    let mut grid = [0u8; 9 * 8];
    for gy in 0..8 {
        let sy0 = (gy * LUMA_H) / 8;
        let sy1 = ((gy + 1) * LUMA_H) / 8;
        for gx in 0..9 {
            let sx0 = (gx * LUMA_W) / 9;
            let sx1 = ((gx + 1) * LUMA_W) / 9;
            let mut sum = 0u32;
            let mut count = 0u32;
            for y in sy0..sy1 {
                let row = y * LUMA_W;
                for x in sx0..sx1 {
                    sum += u32::from(luma[row + x]);
                    count += 1;
                }
            }
            grid[gy * 9 + gx] = sum.checked_div(count).unwrap_or(0) as u8;
        }
    }

    let mut hash = 0u64;
    let mut bit = 0u32;
    for gy in 0..8 {
        for gx in 0..8 {
            if grid[gy * 9 + gx] > grid[gy * 9 + gx + 1] {
                hash |= 1u64 << bit;
            }
            bit += 1;
        }
    }
    hash
}

pub fn hamming_distance(a: u64, b: u64) -> u32 {
    (a ^ b).count_ones()
}

/// Computes number of dirty 20x20 tiles (out of 144) and overall dirty ratio `[0.0, 1.0]`.
pub fn tile_mad_diff(prev: &[u8], curr: &[u8]) -> (u16, f32) {
    if prev.len() != LUMA_W * LUMA_H || curr.len() != LUMA_W * LUMA_H {
        return (TOTAL_TILES as u16, 1.0);
    }
    let mut dirty = 0u16;
    for ty in 0..TILE_ROWS {
        for tx in 0..TILE_COLS {
            let mut abs_sum = 0u32;
            let y0 = ty * TILE_H;
            let x0 = tx * TILE_W;
            for dy in 0..TILE_H {
                let row = (y0 + dy) * LUMA_W + x0;
                for dx in 0..TILE_W {
                    let a = prev[row + dx];
                    let b = curr[row + dx];
                    abs_sum += u32::from(a.abs_diff(b));
                }
            }
            let mad = abs_sum / ((TILE_W * TILE_H) as u32);
            if mad > TILE_DIRTY_MAD_THRESHOLD {
                dirty += 1;
            }
        }
    }
    (dirty, f32::from(dirty) / (TOTAL_TILES as f32))
}

fn tile_means_16x9(luma: &[u8]) -> [u8; TOTAL_TILES] {
    let mut means = [0u8; TOTAL_TILES];
    if luma.len() != LUMA_W * LUMA_H {
        return means;
    }
    for ty in 0..TILE_ROWS {
        for tx in 0..TILE_COLS {
            let mut sum = 0u32;
            let y0 = ty * TILE_H;
            let x0 = tx * TILE_W;
            for dy in 0..TILE_H {
                let row = (y0 + dy) * LUMA_W + x0;
                for dx in 0..TILE_W {
                    sum += u32::from(luma[row + dx]);
                }
            }
            means[ty * TILE_COLS + tx] = (sum / ((TILE_W * TILE_H) as u32)) as u8;
        }
    }
    means
}

fn tile_fp_mad(a: &[u8; TOTAL_TILES], b: &[u8; TOTAL_TILES]) -> u32 {
    let sum: u32 = a
        .iter()
        .zip(b.iter())
        .map(|(x, y)| u32::from(x.abs_diff(*y)))
        .sum();
    sum / (TOTAL_TILES as u32)
}

#[derive(Clone, Debug, PartialEq)]
pub enum DiffAction {
    /// Initial frame or settled changed visual state: write or reuse `revisit_frame_id`.
    CommitNew { dhash64: u64, dirty_ratio: f32 },
    /// Visual state matches a recently seen frame in LRU: append interval to `frame_id`.
    RevisitExisting {
        frame_id: String,
        dhash64: u64,
        dirty_ratio: f32,
    },
    /// Screen changed; waiting for scroll/transition to settle.
    Settling,
    /// Unchanged: extend active interval `end_ms`.
    Unchanged,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum SettleState {
    Idle,
    Settling { since_ms: u64, stable_ticks: u8 },
}

pub struct ChangeDetector {
    prev_luma: Option<Vec<u8>>,
    prev_dhash: u64,
    prev_window_key: Option<String>,
    active_frame_id: Option<String>,
    settle: SettleState,
    pending_dirty_ratio: f32,
    lru: VecDeque<(u64, [u8; TOTAL_TILES], String)>,
}

impl Default for ChangeDetector {
    fn default() -> Self {
        Self::new()
    }
}

impl ChangeDetector {
    pub fn new() -> Self {
        Self {
            prev_luma: None,
            prev_dhash: 0,
            prev_window_key: None,
            active_frame_id: None,
            settle: SettleState::Idle,
            pending_dirty_ratio: 0.0,
            lru: VecDeque::with_capacity(LRU_CAPACITY),
        }
    }

    pub fn is_settling(&self) -> bool {
        matches!(self.settle, SettleState::Settling { .. })
    }

    pub fn register_committed_frame(&mut self, frame_id: String, dhash64: u64) {
        let fp = self
            .prev_luma
            .as_deref()
            .map(tile_means_16x9)
            .unwrap_or([0u8; TOTAL_TILES]);
        self.register_committed_frame_with_fp(frame_id, dhash64, fp);
    }

    pub fn register_committed_frame_with_luma(
        &mut self,
        frame_id: String,
        dhash64: u64,
        luma: Vec<u8>,
    ) {
        let fp = tile_means_16x9(&luma);
        self.prev_luma = Some(luma);
        self.prev_dhash = dhash64;
        self.register_committed_frame_with_fp(frame_id, dhash64, fp);
    }

    fn register_committed_frame_with_fp(
        &mut self,
        frame_id: String,
        dhash64: u64,
        fp: [u8; TOTAL_TILES],
    ) {
        self.active_frame_id = Some(frame_id.clone());
        self.lru.retain(|(_, _, id)| id != &frame_id);
        if self.lru.len() >= LRU_CAPACITY {
            self.lru.pop_front();
        }
        self.lru.push_back((dhash64, fp, frame_id));
    }

    pub fn observe(
        &mut self,
        rgba: &[u8],
        width: u32,
        height: u32,
        window_key: &str,
        timestamp_ms: u64,
    ) -> DiffAction {
        let curr_luma = downscale_luma_320x180(rgba, width, height);
        let curr_dhash = compute_dhash64(&curr_luma);

        let Some(prev_luma) = self.prev_luma.as_ref() else {
            self.prev_luma = Some(curr_luma);
            self.prev_dhash = curr_dhash;
            self.prev_window_key = Some(window_key.to_owned());
            return DiffAction::CommitNew {
                dhash64: curr_dhash,
                dirty_ratio: 1.0,
            };
        };

        let (dirty_tiles, dirty_ratio) = tile_mad_diff(prev_luma, &curr_luma);
        let dhash_dist = hamming_distance(self.prev_dhash, curr_dhash);
        let window_changed = self.prev_window_key.as_deref() != Some(window_key);

        self.prev_luma = Some(curr_luma);
        self.prev_dhash = curr_dhash;
        self.prev_window_key = Some(window_key.to_owned());

        let significant_change = dirty_tiles >= CHANGE_DIRTY_TILES_THRESHOLD
            || dhash_dist >= DHASH_CHANGE_HAMMING_THRESHOLD
            || window_changed;

        match self.settle {
            SettleState::Idle => {
                if !significant_change {
                    return DiffAction::Unchanged;
                }
                self.pending_dirty_ratio = dirty_ratio.max(0.05);
                self.settle = SettleState::Settling {
                    since_ms: timestamp_ms,
                    stable_ticks: 0,
                };
                DiffAction::Settling
            }
            SettleState::Settling {
                since_ms,
                stable_ticks,
            } => {
                if dirty_tiles >= CHANGE_DIRTY_TILES_THRESHOLD || window_changed {
                    self.pending_dirty_ratio = self.pending_dirty_ratio.max(dirty_ratio);
                    if timestamp_ms.saturating_sub(since_ms) < SETTLE_MAX_MS {
                        self.settle = SettleState::Settling {
                            since_ms,
                            stable_ticks: 0,
                        };
                        return DiffAction::Settling;
                    }
                } else if dirty_tiles < SETTLE_DIRTY_TILES_THRESHOLD {
                    let next_stable = stable_ticks.saturating_add(1);
                    if next_stable < SETTLE_REQUIRED_TICKS
                        && timestamp_ms.saturating_sub(since_ms) < SETTLE_MAX_MS
                    {
                        self.settle = SettleState::Settling {
                            since_ms,
                            stable_ticks: next_stable,
                        };
                        return DiffAction::Settling;
                    }
                } else if timestamp_ms.saturating_sub(since_ms) < SETTLE_MAX_MS {
                    return DiffAction::Settling;
                }

                // Settled or max settle timeout reached -> check revisit LRU first.
                self.settle = SettleState::Idle;
                let ratio = self.pending_dirty_ratio;
                self.pending_dirty_ratio = 0.0;

                let curr_fp = self
                    .prev_luma
                    .as_deref()
                    .map(tile_means_16x9)
                    .unwrap_or([0u8; TOTAL_TILES]);

                if let Some((_, _, existing_id)) = self.lru.iter().rev().find(|(h, fp, _)| {
                    hamming_distance(*h, curr_dhash) <= DHASH_REVISIT_HAMMING_THRESHOLD
                        && tile_fp_mad(fp, &curr_fp) <= 8
                }) {
                    let existing_id = existing_id.clone();
                    if self.active_frame_id.as_deref() == Some(existing_id.as_str()) {
                        return DiffAction::Unchanged;
                    }
                    self.active_frame_id = Some(existing_id.clone());
                    return DiffAction::RevisitExisting {
                        frame_id: existing_id,
                        dhash64: curr_dhash,
                        dirty_ratio: ratio,
                    };
                }

                DiffAction::CommitNew {
                    dhash64: curr_dhash,
                    dirty_ratio: ratio,
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_frame(w: u32, h: u32, fill: impl Fn(u32, u32) -> [u8; 4]) -> Vec<u8> {
        let mut buf = vec![0u8; (w * h * 4) as usize];
        for y in 0..h {
            for x in 0..w {
                let px = fill(x, y);
                let idx = ((y * w + x) * 4) as usize;
                buf[idx..idx + 4].copy_from_slice(&px);
            }
        }
        buf
    }

    #[test]
    fn detector_ignores_tiny_cursor_jitter_and_commits_after_settle() {
        let mut det = ChangeDetector::new();
        let slide_a = make_frame(320, 180, |x, _| {
            let v = if x < 160 { 30 } else { 220 };
            [v, v, v, 255]
        });
        let slide_a_cursor = make_frame(320, 180, |x, y| {
            let mut v = if x < 160 { 30 } else { 220 };
            if (10..18).contains(&x) && (10..18).contains(&y) {
                v = 250;
            }
            [v, v, v, 255]
        });
        let slide_b = make_frame(320, 180, |_, y| {
            let v = if y < 90 { 240 } else { 20 };
            [v, v, v, 255]
        });

        let a1 = det.observe(&slide_a, 320, 180, "Keynote:Deck", 0);
        assert!(matches!(a1, DiffAction::CommitNew { .. }));
        if let DiffAction::CommitNew { dhash64, .. } = a1 {
            det.register_committed_frame("s_0".to_owned(), dhash64);
        }

        // Tiny cursor change -> unchanged.
        assert_eq!(
            det.observe(&slide_a_cursor, 320, 180, "Keynote:Deck", 2000),
            DiffAction::Unchanged
        );

        // Major change -> settles over 2 stable ticks before committing.
        assert_eq!(
            det.observe(&slide_b, 320, 180, "Keynote:Deck", 4000),
            DiffAction::Settling
        );
        assert_eq!(
            det.observe(&slide_b, 320, 180, "Keynote:Deck", 5000),
            DiffAction::Settling
        );
        let a2 = det.observe(&slide_b, 320, 180, "Keynote:Deck", 6000);
        assert!(matches!(a2, DiffAction::CommitNew { .. }));
        if let DiffAction::CommitNew { dhash64, .. } = a2 {
            det.register_committed_frame("s_6000".to_owned(), dhash64);
        }

        // Switching back to slide A triggers RevisitExisting instead of duplicating frame.
        assert_eq!(
            det.observe(&slide_a, 320, 180, "Keynote:Deck", 8000),
            DiffAction::Settling
        );
        assert_eq!(
            det.observe(&slide_a, 320, 180, "Keynote:Deck", 9000),
            DiffAction::Settling
        );
        let a3 = det.observe(&slide_a, 320, 180, "Keynote:Deck", 10_000);
        assert!(matches!(
            a3,
            DiffAction::RevisitExisting { ref frame_id, .. } if frame_id == "s_0"
        ));
    }

    #[test]
    fn downscale_luma_handles_dimension_overflow_without_panicking() {
        let out = downscale_luma_320x180(&[], u32::MAX, u32::MAX);
        assert_eq!(out.len(), LUMA_W * LUMA_H);
        assert!(out.iter().all(|&v| v == 0));
    }
}
