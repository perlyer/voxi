use std::{
    fs,
    io::Write,
    path::{Component, Path, PathBuf},
    sync::{
        atomic::{AtomicU64, Ordering},
        Mutex, PoisonError,
    },
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use voxi_domain::{AnalysisNoteV1, AnalysisNotesV1, ConversationId, TranscriptTurn, TranscriptV1};

pub(crate) const SETTINGS_FILE: &str = "settings.json";
pub(crate) const DB_FILE: &str = "voxi.db";
pub(crate) const RECORDINGS_DIR: &str = "recordings";
pub(crate) const SPOOL_DIR: &str = "spool";
pub(crate) const SPOOL_VISUAL_DIR: &str = "spool-visual";
pub(crate) const SCREENSHOTS_FILE: &str = "screenshots.json";
pub(crate) const NOTES_FILE: &str = "notes.json";
pub(crate) const NOTES_DIR: &str = "notes";
pub(crate) const WHISPER_DIR: &str = "whisper";

pub(crate) fn lock_or_recover<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

pub(crate) static ATOMIC_TEMP_SEQ: AtomicU64 = AtomicU64::new(1);

#[cfg(unix)]
pub(crate) fn set_private_dir_permissions(path: &Path) {
    use std::os::unix::fs::PermissionsExt;
    let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o700));
}

#[cfg(not(unix))]
pub(crate) fn set_private_dir_permissions(_path: &Path) {}

#[cfg(unix)]
pub(crate) fn set_private_file_permissions(path: &Path) {
    use std::os::unix::fs::PermissionsExt;
    let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o600));
}

#[cfg(not(unix))]
pub(crate) fn set_private_file_permissions(_path: &Path) {}

pub(crate) fn create_private_dir_all(path: &Path) -> std::io::Result<()> {
    fs::create_dir_all(path)?;
    set_private_dir_permissions(path);
    Ok(())
}

/// Cross-process advisory lockfile around `settings.json` read-modify-write so
/// concurrent `Voxi --mcp` invocations and the desktop app cannot clobber edits.
pub(crate) struct SettingsFileLockGuard {
    path: PathBuf,
}

impl Drop for SettingsFileLockGuard {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

pub(crate) fn acquire_settings_file_lock(
    data_root: &Path,
) -> Result<SettingsFileLockGuard, String> {
    create_private_dir_all(data_root).map_err(|e| format!("Create data_root: {e}"))?;
    let lock_path = data_root.join(format!("{SETTINGS_FILE}.lock"));
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let mut opts = fs::OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        match opts.open(&lock_path) {
            Ok(mut f) => {
                let _ = write!(f, "{}", std::process::id());
                return Ok(SettingsFileLockGuard { path: lock_path });
            }
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => {
                // Reap stale lockfiles left by a crashed process (>15s old).
                if let Ok(meta) = fs::metadata(&lock_path) {
                    if let Ok(modified) = meta.modified() {
                        if modified.elapsed().unwrap_or_default() > Duration::from_secs(15) {
                            let _ = fs::remove_file(&lock_path);
                            continue;
                        }
                    }
                }
                if Instant::now() >= deadline {
                    return Err("Timed out waiting for settings.json lock".to_owned());
                }
                std::thread::sleep(Duration::from_millis(15));
            }
            Err(err) => return Err(format!("Acquire settings lock: {err}")),
        }
    }
}

pub(crate) fn write_file_atomic(dest: &Path, bytes: &[u8]) -> Result<(), String> {
    let parent = dest
        .parent()
        .ok_or_else(|| format!("Missing parent directory for {}", dest.display()))?;
    fs::create_dir_all(parent).map_err(|e| format!("Create {}: {e}", parent.display()))?;
    let name = dest.file_name().and_then(|n| n.to_str()).unwrap_or("file");
    let seq = ATOMIC_TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp = parent.join(format!("{name}.{}.{seq}.part", std::process::id()));
    let write_res = (|| -> std::io::Result<()> {
        let mut opts = fs::OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        let mut file = opts.open(&tmp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        fs::rename(&tmp, dest)?;
        Ok(())
    })();
    if let Err(err) = write_res {
        let _ = fs::remove_file(&tmp);
        return Err(format!("Write {}: {err}", dest.display()));
    }
    Ok(())
}

pub(crate) fn load_turns_from_dir(recordings_root: &Path, id: &str) -> Vec<TranscriptTurn> {
    if ConversationId::parse(id).is_err() {
        return Vec::new();
    }
    let path = recordings_root.join(id).join("transcript.json");
    let Ok(bytes) = fs::read(path) else {
        return Vec::new();
    };
    serde_json::from_slice::<TranscriptV1>(&bytes)
        .map(|doc| doc.turns)
        .unwrap_or_default()
}

pub(crate) fn resolve_safe_recording_path(rec_dir: &Path, rel: &str) -> Result<PathBuf, String> {
    let trimmed = rel.trim();
    if trimmed.is_empty() {
        return Err("Empty relative path".to_owned());
    }
    let rel_path = Path::new(trimmed);
    if rel_path.is_absolute()
        || !rel_path
            .components()
            .all(|c| matches!(c, Component::Normal(_)))
    {
        return Err("Invalid relative path".to_owned());
    }
    let canon_root =
        fs::canonicalize(rec_dir).map_err(|e| format!("Recording directory unavailable: {e}"))?;

    // Reject any symlink along existing components (including the leaf file itself).
    let mut cur = rec_dir.to_path_buf();
    let mut deepest_existing = canon_root.clone();
    for comp in rel_path.components() {
        cur.push(comp);
        match fs::symlink_metadata(&cur) {
            Ok(meta) => {
                if meta.file_type().is_symlink() {
                    return Err("Symlink path inside recording directory rejected".to_owned());
                }
                let canon_cur = fs::canonicalize(&cur)
                    .map_err(|e| format!("Canonicalize recording path: {e}"))?;
                if !canon_cur.starts_with(&canon_root) {
                    return Err("Path escapes recording directory".to_owned());
                }
                deepest_existing = canon_cur;
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => break,
            Err(err) => return Err(format!("Inspect recording path: {err}")),
        }
    }
    if !deepest_existing.starts_with(&canon_root) {
        return Err("Path escapes recording directory".to_owned());
    }
    Ok(rec_dir.join(rel_path))
}

pub(crate) fn notes_json_has_entries(rec_dir: &Path) -> bool {
    fs::read(rec_dir.join(NOTES_FILE))
        .ok()
        .and_then(|bytes| serde_json::from_slice::<AnalysisNotesV1>(&bytes).ok())
        .is_some_and(|doc| !doc.items.is_empty())
}

pub(crate) fn read_file_fingerprint(path: &Path) -> Option<(SystemTime, u64)> {
    let meta = fs::metadata(path).ok()?;
    let modified = meta.modified().ok()?;
    Some((modified, meta.len()))
}

pub(crate) fn export_dir_belongs_to_conversation(dir: &Path, conversation_id: &str) -> bool {
    let marker = format!(
        "conversation_id: \"{}\"",
        escape_yaml_quoted(conversation_id)
    );
    let Ok(entries) = fs::read_dir(dir) else {
        return false;
    };
    let mut has_any_file = false;
    for entry in entries.filter_map(Result::ok) {
        let path = entry.path();
        if path.is_file() {
            has_any_file = true;
            if let Ok(text) = fs::read_to_string(&path) {
                if text.lines().take(10).any(|l| l.trim() == marker) {
                    return true;
                }
            }
        }
    }
    !has_any_file
}

pub(crate) fn write_notes_export_dir(
    base_dir: &Path,
    conversation_id: &str,
    title: &str,
    created_ms: i64,
    notes: &[AnalysisNoteV1],
    legacy_analysis_md: Option<&str>,
) -> Result<String, String> {
    if notes.is_empty() && legacy_analysis_md.is_none() {
        return Err("No AI notes to export for this recording".to_owned());
    }

    let date_prefix = format_date_iso(created_ms);
    let safe_title = sanitize_folder_segment(title);
    let base_folder = format!("{date_prefix} - {safe_title}");
    let mut dest_dir = base_dir.join(&base_folder);
    if dest_dir.exists() && !export_dir_belongs_to_conversation(&dest_dir, conversation_id) {
        let tail_start = conversation_id.len().saturating_sub(8);
        let short = &conversation_id[tail_start..];
        let mut candidate = base_dir.join(format!("{base_folder} ({short})"));
        let mut n = 2usize;
        while candidate.exists() && !export_dir_belongs_to_conversation(&candidate, conversation_id)
        {
            candidate = base_dir.join(format!("{base_folder} ({short}-{n})"));
            n += 1;
        }
        dest_dir = candidate;
    }
    fs::create_dir_all(&dest_dir).map_err(|e| format!("Create export folder: {e}"))?;

    if !notes.is_empty() {
        let mut used_names = std::collections::HashSet::new();
        for note in notes {
            let mut fname = sanitize_template_filename(&note.filename, &note.id);
            if !used_names.insert(fname.to_lowercase()) {
                let stem = fname.strip_suffix(".md").unwrap_or(&fname);
                let mut n = 2usize;
                loop {
                    let cand = format!("{stem}-{n}.md");
                    if used_names.insert(cand.to_lowercase()) {
                        fname = cand;
                        break;
                    }
                    n += 1;
                }
            }
            let out_path = dest_dir.join(&fname);
            let content = format!(
                "---\nconversation_id: \"{}\"\ntitle: \"{}\"\nmeeting: \"{}\"\nmodel: \"{}\"\n---\n\n{}\n",
                escape_yaml_quoted(conversation_id),
                escape_yaml_quoted(&note.title),
                escape_yaml_quoted(title),
                escape_yaml_quoted(&note.model),
                note.markdown.trim()
            );
            fs::write(&out_path, content)
                .map_err(|e| format!("Write {}: {e}", out_path.display()))?;
        }
    } else if let Some(rendered_md) = legacy_analysis_md {
        let md = format!(
            "---\nconversation_id: \"{}\"\n---\n\n{}",
            escape_yaml_quoted(conversation_id),
            rendered_md
        );
        let out_path = dest_dir.join("summary.md");
        fs::write(&out_path, md).map_err(|e| format!("Write {}: {e}", out_path.display()))?;
    }

    Ok(dest_dir.to_string_lossy().into_owned())
}

pub(crate) fn sanitize_folder_segment(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len().min(64));
    for ch in raw.trim().chars() {
        if ch.is_alphanumeric() || ch == ' ' || ch == '-' || ch == '_' {
            out.push(ch);
        } else {
            out.push(' ');
        }
        if out.chars().count() >= 56 {
            break;
        }
    }
    let compact = out.split_whitespace().collect::<Vec<_>>().join(" ");
    if compact.is_empty() {
        "meeting".to_owned()
    } else {
        compact
    }
}

pub(crate) fn now_unix_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

pub(crate) fn default_true() -> bool {
    true
}

/// Days since Unix epoch (1970-01-01) for a civil calendar date (Howard Hinnant's algorithm).
pub(crate) fn days_from_civil(year: i64, month: u32, day: u32) -> i64 {
    let y = if month <= 2 { year - 1 } else { year };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = (y - era * 400) as u64;
    let m = u64::from(month);
    let d = u64::from(day);
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + (doe as i64) - 719_468
}

/// Civil calendar date `(year, month, day)` from days since Unix epoch (Howard Hinnant's algorithm).
pub(crate) fn civil_from_days(days_since_epoch: i64) -> (i64, u32, u32) {
    let z = days_since_epoch + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = (if mp < 10 { mp + 3 } else { mp - 9 }) as u32;
    let year = if m <= 2 { y + 1 } else { y };
    (year, m, d)
}

pub(crate) fn days_in_month(year: i64, month: u32) -> u32 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            let leap = (year % 4 == 0 && year % 100 != 0) || (year % 400 == 0);
            if leap {
                29
            } else {
                28
            }
        }
        _ => 30,
    }
}

pub(crate) fn format_date_iso(ms: i64) -> String {
    let secs = ms.div_euclid(1000);
    let (year, m, d) = civil_from_days(secs.div_euclid(86_400));
    format!("{year:04}-{m:02}-{d:02}")
}

pub(crate) fn escape_yaml_quoted(raw: &str) -> String {
    raw.replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace(['\r', '\n'], " ")
}

pub fn sanitize_template_filename(raw: &str, fallback_id: &str) -> String {
    let trimmed = raw.trim();
    let stem = trimmed
        .strip_suffix(".md")
        .or_else(|| trimmed.strip_suffix(".MD"))
        .unwrap_or(trimmed);
    let mut clean = String::with_capacity(stem.len().min(64));
    for ch in stem.chars() {
        if ch.is_alphanumeric() || ch == '-' || ch == '_' {
            clean.push(ch);
        } else if ch.is_whitespace() && !clean.ends_with('-') && !clean.is_empty() {
            clean.push('-');
        }
        if clean.len() >= 60 {
            break;
        }
    }
    let clean = clean.trim_matches('-').to_owned();
    let base = if clean.is_empty() {
        let fb: String = fallback_id
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
            .take(40)
            .collect();
        if fb.is_empty() {
            "note".to_owned()
        } else {
            fb
        }
    } else {
        clean
    };
    format!("{base}.md")
}
