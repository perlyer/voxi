use std::{
    fs,
    io::{Cursor, Write},
    path::{Component, Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    time::{Duration, SystemTime},
};

use image::{codecs::jpeg::JpegEncoder, DynamicImage};
use voxi_domain::{ScreenshotEntry, ScreenshotsV1};

use crate::render::flatten_annotated_jpeg;

const FILMSTRIP_MAX_DIM: u32 = 1920;
const FILMSTRIP_JPEG_QUALITY: u8 = 88;

pub(super) fn safe_visual_file_name(entry: &ScreenshotEntry) -> String {
    let fallback = || format!("{}.jpg", entry.id);
    let mut comps = Path::new(&entry.relative_path).components();
    let (Some(Component::Normal(dir)), Some(Component::Normal(file)), None) =
        (comps.next(), comps.next(), comps.next())
    else {
        return fallback();
    };
    if dir != "screenshots" && dir != "filmstrip" {
        return fallback();
    }
    let name = file.to_string_lossy();
    if name.is_empty() || name.contains('/') || name.contains('\\') || name == "." || name == ".." {
        return fallback();
    }
    name.into_owned()
}

/// Resolves a `ScreenshotEntry::relative_path` strictly under `recording_dir/{screenshots,filmstrip}/<file>`,
/// rejecting traversal components, unexpected subdirs, and symlinks on either the directory or file.
pub(super) fn resolve_confined_visual_file(
    recording_dir: &Path,
    relative_path: &str,
) -> Option<PathBuf> {
    let mut comps = Path::new(relative_path).components();
    let (Some(Component::Normal(dir)), Some(Component::Normal(file)), None) =
        (comps.next(), comps.next(), comps.next())
    else {
        return None;
    };
    if dir != "screenshots" && dir != "filmstrip" {
        return None;
    }
    let sub_dir = recording_dir.join(dir);
    let dir_meta = fs::symlink_metadata(&sub_dir).ok()?;
    if dir_meta.file_type().is_symlink() || !dir_meta.file_type().is_dir() {
        return None;
    }
    let full = sub_dir.join(file);
    let file_meta = fs::symlink_metadata(&full).ok()?;
    if file_meta.file_type().is_symlink() || !file_meta.file_type().is_file() {
        return None;
    }
    Some(full)
}

pub(super) fn is_symlink_path(path: &Path) -> bool {
    fs::symlink_metadata(path)
        .map(|m| m.file_type().is_symlink())
        .unwrap_or(false)
}

pub(super) fn ocr_bytes_for_entry(entry: &ScreenshotEntry, raw_bytes: &[u8]) -> Option<Vec<u8>> {
    if entry.annotations.has_redaction() {
        flatten_annotated_jpeg(raw_bytes, &entry.annotations, None, 90).ok()
    } else {
        Some(raw_bytes.to_vec())
    }
}

pub(super) fn downscale_jpeg_for_filmstrip(
    src_bytes: &[u8],
) -> Result<(Vec<u8>, u32, u32), String> {
    let decoded =
        image::load_from_memory(src_bytes).map_err(|e| format!("Decode for filmstrip: {e}"))?;
    let (w, h) = (decoded.width(), decoded.height());
    let longest = w.max(h);
    let resized = if longest > FILMSTRIP_MAX_DIM {
        let scale = f64::from(FILMSTRIP_MAX_DIM) / f64::from(longest);
        let nw = ((f64::from(w) * scale).round() as u32).max(1);
        let nh = ((f64::from(h) * scale).round() as u32).max(1);
        DynamicImage::ImageRgba8(decoded.to_rgba8())
            .resize_exact(nw, nh, image::imageops::FilterType::Lanczos3)
            .to_rgb8()
    } else {
        decoded.to_rgb8()
    };
    let (rw, rh) = resized.dimensions();
    let mut out = Cursor::new(Vec::with_capacity(64 * 1024));
    let mut enc = JpegEncoder::new_with_quality(&mut out, FILMSTRIP_JPEG_QUALITY);
    enc.encode(&resized, rw, rh, image::ExtendedColorType::Rgb8)
        .map_err(|e| format!("Encode filmstrip JPEG: {e}"))?;
    Ok((out.into_inner(), rw, rh))
}

/// Prunes expired filmstrip caches (older than `retention_days`) and enforces global
/// `disk_budget_mb` by deleting oldest filmstrip folders first. Never deletes promoted/pinned
/// screenshots in `screenshots/`. Updates `screenshots.json` atomically when a recording's
/// `filmstrip/` folder is removed so deleted filmstrip-only entries do not 404 in the UI.
pub fn prune_filmstrip_storage(
    recordings_root: &Path,
    retention_days: u16,
    disk_budget_mb: u32,
) -> u64 {
    let Ok(entries) = fs::read_dir(recordings_root) else {
        return 0;
    };
    let now = SystemTime::now();
    let ttl = Duration::from_secs(u64::from(retention_days.max(1)) * 86_400);
    let mut reclaimed = 0u64;
    let mut total_visual_bytes = 0u64;
    let mut filmstrip_dirs: Vec<(SystemTime, PathBuf, PathBuf, u64)> = Vec::new();

    for entry in entries.filter_map(Result::ok) {
        let rec_dir = entry.path();
        let Ok(rec_meta) = fs::symlink_metadata(&rec_dir) else {
            continue;
        };
        if rec_meta.file_type().is_symlink() || !rec_meta.file_type().is_dir() {
            continue;
        }
        total_visual_bytes =
            total_visual_bytes.saturating_add(dir_bytes(&rec_dir.join("screenshots")));

        let film_dir = rec_dir.join("filmstrip");
        let Ok(film_meta) = fs::symlink_metadata(&film_dir) else {
            continue;
        };
        if film_meta.file_type().is_symlink() || !film_meta.file_type().is_dir() {
            continue;
        }
        let mtime = film_meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
        let size = dir_bytes(&film_dir);
        let expired = now
            .duration_since(mtime)
            .map(|age| age > ttl)
            .unwrap_or(false);
        if expired {
            if fs::remove_dir_all(&film_dir).is_ok() {
                reconcile_pruned_filmstrip_json(&rec_dir);
                reclaimed = reclaimed.saturating_add(size);
            }
        } else {
            total_visual_bytes = total_visual_bytes.saturating_add(size);
            filmstrip_dirs.push((mtime, rec_dir, film_dir, size));
        }
    }

    let budget_bytes = u64::from(disk_budget_mb.max(50)) * 1024 * 1024;
    if total_visual_bytes > budget_bytes {
        filmstrip_dirs.sort_by_key(|(mtime, _, _, _)| *mtime);
        for (_, rec_dir, film_dir, size) in filmstrip_dirs {
            if total_visual_bytes <= budget_bytes {
                break;
            }
            if fs::remove_dir_all(&film_dir).is_ok() {
                reconcile_pruned_filmstrip_json(&rec_dir);
                total_visual_bytes = total_visual_bytes.saturating_sub(size);
                reclaimed = reclaimed.saturating_add(size);
            }
        }
    }

    reclaimed
}

pub(super) fn reconcile_pruned_filmstrip_json(rec_dir: &Path) {
    static TMP_SEQ: AtomicU64 = AtomicU64::new(1);
    let json_path = rec_dir.join("screenshots.json");
    let Ok(meta) = fs::symlink_metadata(&json_path) else {
        return;
    };
    if meta.file_type().is_symlink() || !meta.file_type().is_file() {
        return;
    }
    let Ok(raw) = fs::read(&json_path) else {
        return;
    };
    let Ok(mut doc) = serde_json::from_slice::<ScreenshotsV1>(&raw) else {
        return;
    };
    let prev_len = doc.items.len();
    let mut changed = false;
    doc.items
        .retain(|item| !item.relative_path.starts_with("filmstrip/"));
    if doc.items.len() != prev_len {
        changed = true;
    }
    for item in &mut doc.items {
        if item.filmstrip_path.is_some() {
            item.filmstrip_path = None;
            changed = true;
        }
    }
    if !changed {
        return;
    }
    let Ok(serialized) = serde_json::to_string_pretty(&doc) else {
        return;
    };
    let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp = rec_dir.join(format!(
        "screenshots.json.{}.{seq}.part",
        std::process::id()
    ));
    let write_res = (|| -> std::io::Result<()> {
        let mut opts = fs::OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        let mut file = opts.open(&tmp)?;
        file.write_all(serialized.as_bytes())?;
        file.sync_all()?;
        drop(file);
        fs::rename(&tmp, &json_path)?;
        Ok(())
    })();
    if write_res.is_err() {
        let _ = fs::remove_file(&tmp);
    }
}

pub(super) fn dir_bytes(path: &Path) -> u64 {
    let Ok(meta) = fs::symlink_metadata(path) else {
        return 0;
    };
    if meta.file_type().is_symlink() || !meta.file_type().is_dir() {
        return 0;
    }
    let Ok(entries) = fs::read_dir(path) else {
        return 0;
    };
    entries
        .filter_map(Result::ok)
        .filter_map(|e| {
            let ft = e.file_type().ok()?;
            if ft.is_symlink() || !ft.is_file() {
                return None;
            }
            e.metadata().ok()
        })
        .map(|m| m.len())
        .sum()
}
