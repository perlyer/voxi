use std::{
    fs,
    io::{self, BufReader, Write},
    path::{Component, Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
};

use sha2::{Digest, Sha256};
use tokio::io::AsyncWriteExt;

use crate::types::{AssetError, DownloadProgress};

const ALLOWED_DOWNLOAD_HOSTS: &[&str] = &[
    "huggingface.co",
    "hf.co",
    "github.com",
    "githubusercontent.com",
];

pub(super) fn is_allowed_asset_url(url: &str) -> bool {
    let Ok(parsed) = reqwest::Url::parse(url) else {
        return false;
    };
    if parsed.scheme() != "https" || !parsed.username().is_empty() || parsed.password().is_some() {
        return false;
    }
    let Some(host) = parsed.host_str() else {
        return false;
    };
    let lower = host.to_ascii_lowercase();
    ALLOWED_DOWNLOAD_HOSTS
        .iter()
        .any(|allowed| lower == *allowed || lower.ends_with(&format!(".{allowed}")))
}

fn asset_download_redirect_policy() -> reqwest::redirect::Policy {
    reqwest::redirect::Policy::custom(|attempt| {
        if attempt.previous().len() >= 10 {
            return attempt.error("too many redirects while downloading asset");
        }
        if is_allowed_asset_url(attempt.url().as_str()) {
            attempt.follow()
        } else {
            attempt.error("blocked redirect to untrusted asset host")
        }
    })
}

pub(super) async fn download_file_with_optional_sha256<F>(
    url: &str,
    target: &Path,
    expected_sha256: Option<&str>,
    item_label: &str,
    cancel: Arc<AtomicBool>,
    on_progress: &mut F,
) -> Result<(), AssetError>
where
    F: FnMut(DownloadProgress),
{
    if !is_allowed_asset_url(url) {
        return Err(AssetError::Network(format!(
            "refusing download from untrusted host: {url}"
        )));
    }
    let part = target.with_extension("part");
    let _ = fs::remove_file(&part);

    let client = reqwest::Client::builder()
        .user_agent("Voxi/0.5")
        .connect_timeout(std::time::Duration::from_secs(30))
        .read_timeout(std::time::Duration::from_secs(60))
        .redirect(asset_download_redirect_policy())
        .build()
        .map_err(|e| AssetError::Network(e.to_string()))?;

    let send_fut = client.get(url).send();
    tokio::pin!(send_fut);
    let mut response = loop {
        if cancel.load(Ordering::Acquire) {
            return Err(AssetError::Cancelled);
        }
        tokio::select! {
            res = &mut send_fut => {
                break res.map_err(|e| AssetError::Network(e.to_string()))?;
            }
            _ = tokio::time::sleep(std::time::Duration::from_millis(250)) => {}
        }
    };

    if !response.status().is_success() {
        return Err(AssetError::Network(format!("HTTP {}", response.status())));
    }

    let total_bytes = response.content_length().unwrap_or(0);
    let mut file = tokio::fs::File::create(&part).await?;
    let mut hasher = Sha256::new();
    let mut received_bytes = 0_u64;
    let mut last_emit = std::time::Instant::now();
    let mut idle_elapsed = std::time::Duration::ZERO;

    loop {
        if cancel.load(Ordering::Acquire) {
            drop(file);
            let _ = fs::remove_file(&part);
            return Err(AssetError::Cancelled);
        }
        let next_chunk = tokio::select! {
            chunk = response.chunk() => {
                idle_elapsed = std::time::Duration::ZERO;
                match chunk {
                    Ok(c) => c,
                    Err(e) => {
                        drop(file);
                        let _ = fs::remove_file(&part);
                        return Err(AssetError::Network(e.to_string()));
                    }
                }
            }
            _ = tokio::time::sleep(std::time::Duration::from_millis(250)) => {
                idle_elapsed += std::time::Duration::from_millis(250);
                if idle_elapsed >= std::time::Duration::from_secs(60) {
                    drop(file);
                    let _ = fs::remove_file(&part);
                    return Err(AssetError::Network("download read timed out".to_owned()));
                }
                continue;
            }
        };
        match next_chunk {
            Some(chunk) => {
                if let Err(err) = file.write_all(&chunk).await {
                    drop(file);
                    let _ = fs::remove_file(&part);
                    return Err(err.into());
                }
                if expected_sha256.is_some() {
                    hasher.update(&chunk);
                }
                received_bytes += chunk.len() as u64;
                if last_emit.elapsed() >= std::time::Duration::from_millis(120) {
                    on_progress(DownloadProgress {
                        item: item_label.to_owned(),
                        received_bytes,
                        total_bytes,
                    });
                    last_emit = std::time::Instant::now();
                }
            }
            None => break,
        }
    }

    on_progress(DownloadProgress {
        item: item_label.to_owned(),
        received_bytes,
        total_bytes,
    });
    file.sync_all().await?;
    drop(file);

    if let Some(expected) = expected_sha256 {
        let actual_sha = format!("{:x}", hasher.finalize());
        if actual_sha != expected {
            let _ = fs::remove_file(&part);
            return Err(AssetError::ChecksumMismatch {
                expected: expected.to_owned(),
                actual: actual_sha,
            });
        }
    }

    if target.exists() {
        let _ = fs::remove_file(target);
    }
    fs::rename(&part, target)?;
    Ok(())
}

pub(super) async fn download_verified_file<F>(
    url: &str,
    target: &Path,
    expected_sha256: &str,
    item_label: &str,
    cancel: Arc<AtomicBool>,
    on_progress: &mut F,
) -> Result<(), AssetError>
where
    F: FnMut(DownloadProgress),
{
    download_file_with_optional_sha256(
        url,
        target,
        Some(expected_sha256),
        item_label,
        cancel,
        on_progress,
    )
    .await
}

pub fn extract_zip_safely(archive_path: &Path, dest_dir: &Path) -> Result<(), AssetError> {
    let file = fs::File::open(archive_path)?;
    let mut archive = zip::ZipArchive::new(file).map_err(|e| AssetError::Archive(e.to_string()))?;
    for i in 0..archive.len() {
        let mut entry = archive
            .by_index(i)
            .map_err(|e| AssetError::Archive(e.to_string()))?;
        let rel = entry
            .enclosed_name()
            .ok_or_else(|| AssetError::Archive("unsafe path in zip archive".to_owned()))?;
        validate_rel_path(&rel)?;
        let out_path = dest_dir.join(rel);
        if entry.is_dir() {
            fs::create_dir_all(&out_path)?;
        } else {
            if let Some(parent) = out_path.parent() {
                fs::create_dir_all(parent)?;
            }
            let mut out = fs::File::create(&out_path)?;
            io::copy(&mut entry, &mut out)?;
            out.flush()?;
        }
    }
    Ok(())
}

pub fn extract_tar_bz2_safely(archive_path: &Path, dest_dir: &Path) -> Result<(), AssetError> {
    let file = fs::File::open(archive_path)?;
    let decoder = bzip2_rs::DecoderReader::new(BufReader::new(file));
    extract_tar_reader_safely(decoder, dest_dir)
}

pub(super) fn ensure_safe_dir_components(
    dest_dir: &Path,
    canon_dest: &Path,
    rel_dir: &Path,
) -> Result<PathBuf, AssetError> {
    let mut cur = dest_dir.to_path_buf();
    for comp in rel_dir.components() {
        match comp {
            Component::CurDir => {}
            Component::Normal(seg) => {
                cur.push(seg);
                match fs::symlink_metadata(&cur) {
                    Ok(meta) => {
                        if meta.file_type().is_symlink() || !meta.file_type().is_dir() {
                            return Err(AssetError::Archive(
                                "archive path traverses non-directory or symlink component"
                                    .to_owned(),
                            ));
                        }
                    }
                    Err(e) if e.kind() == io::ErrorKind::NotFound => {
                        fs::create_dir(&cur)?;
                    }
                    Err(e) => return Err(e.into()),
                }
            }
            _ => {
                return Err(AssetError::Archive(
                    "unsafe path component in archive".to_owned(),
                ));
            }
        }
    }
    let canon_cur = fs::canonicalize(&cur)?;
    if !canon_cur.starts_with(canon_dest) {
        return Err(AssetError::Archive(
            "archive directory escapes destination".to_owned(),
        ));
    }
    Ok(canon_cur)
}

pub(super) fn extract_tar_reader_safely<R: io::Read>(
    reader: R,
    dest_dir: &Path,
) -> Result<(), AssetError> {
    fs::create_dir_all(dest_dir)?;
    let canon_dest = fs::canonicalize(dest_dir)?;
    let mut archive = tar::Archive::new(reader);
    let entries = archive
        .entries()
        .map_err(|e| AssetError::Archive(e.to_string()))?;

    for item in entries {
        let mut entry = item.map_err(|e| AssetError::Archive(e.to_string()))?;
        let rel = entry
            .path()
            .map_err(|e| AssetError::Archive(e.to_string()))?
            .into_owned();
        validate_rel_path(&rel)?;
        let kind = entry.header().entry_type();

        if kind.is_dir() {
            ensure_safe_dir_components(dest_dir, &canon_dest, &rel)?;
            continue;
        }

        let Some(file_name) = rel.file_name() else {
            return Err(AssetError::Archive(
                "archive entry missing file name".to_owned(),
            ));
        };
        let parent_rel = rel.parent().unwrap_or_else(|| Path::new(""));
        let canon_parent = ensure_safe_dir_components(dest_dir, &canon_dest, parent_rel)?;
        let out_path = canon_parent.join(file_name);

        if kind.is_symlink() {
            let link_target = entry
                .link_name()
                .map_err(|e| AssetError::Archive(e.to_string()))?
                .ok_or_else(|| AssetError::Archive("missing symlink target".to_owned()))?
                .into_owned();
            validate_rel_symlink(&out_path, &canon_dest, &link_target)?;
            #[cfg(unix)]
            {
                if let Ok(existing) = fs::symlink_metadata(&out_path) {
                    if existing.file_type().is_dir() && !existing.file_type().is_symlink() {
                        return Err(AssetError::Archive(
                            "symlink cannot overwrite existing directory".to_owned(),
                        ));
                    }
                    fs::remove_file(&out_path)?;
                }
                std::os::unix::fs::symlink(&link_target, &out_path)?;
            }
            continue;
        }

        if kind.is_file() {
            if let Ok(existing) = fs::symlink_metadata(&out_path) {
                if existing.file_type().is_dir() && !existing.file_type().is_symlink() {
                    return Err(AssetError::Archive(
                        "regular file cannot overwrite existing directory".to_owned(),
                    ));
                }
                fs::remove_file(&out_path)?;
            }
            let mut opts = fs::OpenOptions::new();
            opts.write(true).create_new(true);
            let mut out = opts.open(&out_path)?;
            io::copy(&mut entry, &mut out)?;
            out.flush()?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let mode = entry.header().mode().unwrap_or(0o644);
                let is_bin = rel
                    .components()
                    .any(|c| c.as_os_str() == std::ffi::OsStr::new("bin"));
                if is_bin || (mode & 0o111 != 0) {
                    out.set_permissions(fs::Permissions::from_mode(0o755))?;
                }
            }
        }
    }

    Ok(())
}

pub(super) fn validate_rel_path(rel: &Path) -> Result<(), AssetError> {
    if rel.components().any(|c| {
        matches!(
            c,
            Component::ParentDir | Component::RootDir | Component::Prefix(_)
        )
    }) {
        return Err(AssetError::Archive("path traversal rejected".to_owned()));
    }
    Ok(())
}

pub(super) fn validate_rel_symlink(
    out_path: &Path,
    dest_dir: &Path,
    target: &Path,
) -> Result<(), AssetError> {
    validate_rel_symlink_depth(out_path, dest_dir, target, 0)
}

fn validate_rel_symlink_depth(
    out_path: &Path,
    dest_dir: &Path,
    target: &Path,
    depth: usize,
) -> Result<(), AssetError> {
    const MAX_SYMLINK_DEPTH: usize = 16;
    if depth > MAX_SYMLINK_DEPTH {
        return Err(AssetError::Archive(
            "symlink chain exceeds maximum depth".to_owned(),
        ));
    }
    if target.is_absolute() {
        return Err(AssetError::Archive(
            "absolute symlink target rejected".to_owned(),
        ));
    }
    let parent = out_path.parent().unwrap_or(dest_dir);
    let target_components: Vec<Component<'_>> = target.components().collect();

    // Reject `..` after any normal path segment (e.g. `a/up/../outside`), which is only
    // needed to pivot through an intermediate directory symlink (regardless of archive order).
    let mut seen_normal = false;
    for comp in &target_components {
        match comp {
            Component::CurDir => {}
            Component::Normal(_) => seen_normal = true,
            Component::ParentDir if seen_normal => {
                return Err(AssetError::Archive(
                    "symlink target with parent traversal after path segment rejected".to_owned(),
                ));
            }
            Component::ParentDir => {}
            Component::RootDir | Component::Prefix(_) => {
                return Err(AssetError::Archive(
                    "absolute symlink target rejected".to_owned(),
                ));
            }
        }
    }

    // Walk `parent` -> `target`, verifying every step stays confined within `dest_dir` and
    // resolving any existing symlink already extracted on disk.
    let mut cur = PathBuf::new();
    for component in parent.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                if !cur.pop() {
                    return Err(AssetError::Archive(
                        "symlink escapes destination".to_owned(),
                    ));
                }
            }
            other => cur.push(other),
        }
    }
    if !cur.starts_with(dest_dir) {
        return Err(AssetError::Archive(
            "symlink parent escapes destination".to_owned(),
        ));
    }

    let last_idx = target_components.len().saturating_sub(1);
    for (idx, component) in target_components.iter().enumerate() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                if !cur.pop() || !cur.starts_with(dest_dir) {
                    return Err(AssetError::Archive(
                        "symlink escapes destination".to_owned(),
                    ));
                }
            }
            Component::Normal(seg) => {
                cur.push(seg);
                if let Ok(meta) = fs::symlink_metadata(&cur) {
                    if meta.file_type().is_symlink() {
                        if idx < last_idx {
                            return Err(AssetError::Archive(
                                "symlink target traverses existing symlink".to_owned(),
                            ));
                        }
                        let next_target = fs::read_link(&cur)?;
                        validate_rel_symlink_depth(&cur, dest_dir, &next_target, depth + 1)?;
                    }
                }
            }
            Component::RootDir | Component::Prefix(_) => {
                return Err(AssetError::Archive(
                    "absolute symlink target rejected".to_owned(),
                ));
            }
        }
    }

    if !cur.starts_with(dest_dir) {
        return Err(AssetError::Archive(
            "symlink escapes destination".to_owned(),
        ));
    }
    if let (Ok(canon_dest), Ok(canon_target)) = (fs::canonicalize(dest_dir), fs::canonicalize(&cur))
    {
        if !canon_target.starts_with(&canon_dest) {
            return Err(AssetError::Archive(
                "symlink resolves outside destination".to_owned(),
            ));
        }
    }
    Ok(())
}
