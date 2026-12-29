use std::{
    collections::HashMap,
    fs::{self, File},
    io::{Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};

use sha2::{Digest, Sha256};
use voxi_domain::{ArtifactV1, ConversationId, ManifestV1, TrackRole};

use super::{CanonicalArtifactV1, MaterializeError, MaterializedArtifact};

/// Windows `FILE_ATTRIBUTE_REPARSE_POINT`, per the Win32 API. This is
/// platform-independent data (not an API call), so the constant and the
/// classification helper below are defined and unit-tested unconditionally,
/// even though the only caller is `#[cfg(windows)]`.
#[cfg_attr(not(windows), allow(dead_code))]
pub(super) const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0000_0400;

#[cfg_attr(not(windows), allow(dead_code))]
pub(super) fn is_reparse_point_attribute(attributes: u32) -> bool {
    attributes & FILE_ATTRIBUTE_REPARSE_POINT != 0
}

/// True if a filesystem link count indicates the file has additional hard
/// links beyond the one path being verified. Shared by the Unix (`nlink`)
/// and Windows (`nNumberOfLinks`) identity checks.
pub(super) fn exceeds_single_link(link_count: u64) -> bool {
    link_count != 1
}

pub(super) struct RoleFormat {
    pub(super) sample_rate: u32,
    pub(super) channels: u32,
    pub(super) bits_per_sample: u32,
}
impl PartialEq for RoleFormat {
    fn eq(&self, other: &Self) -> bool {
        self.sample_rate == other.sample_rate
            && self.channels == other.channels
            && self.bits_per_sample == other.bits_per_sample
    }
}

#[derive(Clone, Copy)]
pub(super) struct SegmentRecord {
    pub(super) identity: FileIdentity,
    pub(super) sha256: [u8; 32],
}

pub(super) struct RolePlan {
    pub(super) paths: Vec<String>,
    pub(super) format: RoleFormat,
    pub(super) frames: u64,
    pub(super) records: Vec<SegmentRecord>,
}

pub(super) fn build_role_plan(
    root: &Path,
    by_role: &HashMap<TrackRole, Vec<String>>,
    artifacts_by_path: &HashMap<&str, &ArtifactV1>,
    role: TrackRole,
) -> Result<RolePlan, MaterializeError> {
    let paths = by_role
        .get(&role)
        .cloned()
        .ok_or(MaterializeError::MissingTrack)?;
    let (records, format, frames) = verify_and_probe_role(root, &paths, artifacts_by_path)?;
    Ok(RolePlan {
        paths,
        format,
        frames,
        records,
    })
}

pub(super) fn check_output_not_aliasing_source(
    output_parent: &Path,
    source_root: &Path,
) -> Result<(), MaterializeError> {
    let output_canonical = fs::canonicalize(output_parent).map_err(|_| MaterializeError::Io)?;
    let source_canonical = fs::canonicalize(source_root).map_err(|_| MaterializeError::Io)?;
    if output_canonical == source_canonical
        || output_canonical.starts_with(&source_canonical)
        || source_canonical.starts_with(&output_canonical)
    {
        return Err(MaterializeError::OutputAliasesSource);
    }
    Ok(())
}

pub(super) fn parse_segment_name(name: &str) -> Option<(TrackRole, u64)> {
    let (role, rest) = if let Some(rest) = name.strip_prefix("microphone_") {
        (TrackRole::Microphone, rest)
    } else {
        (TrackRole::System, name.strip_prefix("system_")?)
    };
    let digits = rest.strip_suffix(".flac")?;
    if digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    if digits.len() > 1 && digits.starts_with('0') {
        return None;
    }
    digits.parse::<u64>().ok().map(|index| (role, index))
}

pub(super) fn ordered_segments_by_role(
    manifest: &ManifestV1,
) -> Result<HashMap<TrackRole, Vec<String>>, MaterializeError> {
    let mut buckets: HashMap<TrackRole, Vec<(u64, String)>> = HashMap::new();
    for artifact in &manifest.artifacts {
        let (role, index) =
            parse_segment_name(&artifact.relative_path).ok_or(MaterializeError::ForeignArtifact)?;
        let bucket = buckets.entry(role).or_default();
        if bucket.iter().any(|(existing, _)| *existing == index) {
            return Err(MaterializeError::DuplicateArtifact);
        }
        bucket.push((index, artifact.relative_path.clone()));
    }
    let mut result = HashMap::new();
    for role in [TrackRole::Microphone, TrackRole::System] {
        let mut bucket = buckets
            .remove(&role)
            .ok_or(MaterializeError::MissingTrack)?;
        bucket.sort_by_key(|(index, _)| *index);
        for (expected, (index, _)) in bucket.iter().enumerate() {
            if *index != expected as u64 {
                return Err(MaterializeError::ManifestGap);
            }
        }
        result.insert(role, bucket.into_iter().map(|(_, name)| name).collect());
    }
    Ok(result)
}

/// Cross-platform file identity, captured without trusting a decode/encode
/// pass to detect a swapped or additionally-hard-linked source file.
///
/// - Unix: `(nlink, dev, ino)`.
/// - Windows: `(nNumberOfLinks, dwVolumeSerialNumber, file index)`, obtained
///   via `GetFileInformationByHandle` (the link count and file identity are
///   not exposed through stable `std::fs::Metadata` on Windows).
#[derive(Clone, Copy, Eq, PartialEq)]
pub(super) struct FileIdentity {
    pub(super) len: u64,
    link_count: u64,
    device_id: u64,
    file_id: u64,
}

pub(super) fn is_real_dir(meta: &fs::Metadata) -> bool {
    if meta.file_type().is_symlink() {
        return false;
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if is_reparse_point_attribute(meta.file_attributes()) {
            return false;
        }
    }
    meta.file_type().is_dir()
}

pub(super) fn verify_regular_file(path: &Path) -> Result<FileIdentity, MaterializeError> {
    let meta = fs::symlink_metadata(path).map_err(|_| MaterializeError::Io)?;
    if meta.file_type().is_symlink() {
        return Err(MaterializeError::SymlinkRejected);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if is_reparse_point_attribute(meta.file_attributes()) {
            return Err(MaterializeError::SymlinkRejected);
        }
    }
    if !meta.is_file() {
        return Err(MaterializeError::NotRegularFile);
    }
    #[cfg(unix)]
    let (link_count, device_id, file_id) = {
        use std::os::unix::fs::MetadataExt;
        (meta.nlink(), meta.dev(), meta.ino())
    };
    #[cfg(windows)]
    let (link_count, device_id, file_id) =
        windows_path_identity(path).map_err(|_| MaterializeError::Io)?;
    if exceeds_single_link(link_count) {
        return Err(MaterializeError::HardlinkRejected);
    }
    Ok(FileIdentity {
        len: meta.len(),
        link_count,
        device_id,
        file_id,
    })
}

pub(super) fn verify_identity(
    file: &File,
    expected: &FileIdentity,
) -> Result<(), MaterializeError> {
    let actual_len = file.metadata().map_err(|_| MaterializeError::Io)?.len();
    if actual_len != expected.len {
        return Err(MaterializeError::SourceMutated);
    }
    #[cfg(unix)]
    let (link_count, device_id, file_id) = {
        use std::os::unix::fs::MetadataExt;
        let meta = file.metadata().map_err(|_| MaterializeError::Io)?;
        (meta.nlink(), meta.dev(), meta.ino())
    };
    #[cfg(windows)]
    let (link_count, device_id, file_id) =
        opened_file_identity(file).map_err(|_| MaterializeError::Io)?;
    if link_count != expected.link_count
        || device_id != expected.device_id
        || file_id != expected.file_id
    {
        return Err(MaterializeError::SourceMutated);
    }
    Ok(())
}

#[cfg(unix)]
pub(super) fn open_no_follow(path: &Path) -> std::io::Result<File> {
    use std::os::unix::{
        fs::{MetadataExt, OpenOptionsExt},
        io::AsRawFd,
    };
    let file = fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)?;
    let meta = file.metadata()?;
    if !meta.file_type().is_file() || exceeds_single_link(meta.nlink()) {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "path is not a single-linked regular file",
        ));
    }
    let fd = file.as_raw_fd();
    // SAFETY: `fd` is a valid, open file descriptor owned by `file`.
    let flags = unsafe { libc::fcntl(fd, libc::F_GETFL) };
    if flags < 0 {
        return Err(std::io::Error::last_os_error());
    }
    // SAFETY: clearing `O_NONBLOCK` after `fstat` confirmed a regular file is valid.
    if unsafe { libc::fcntl(fd, libc::F_SETFL, flags & !libc::O_NONBLOCK) } < 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(file)
}

#[cfg(windows)]
pub(super) fn open_no_follow(path: &Path) -> std::io::Result<File> {
    use std::os::windows::fs::OpenOptionsExt;
    use windows_sys::Win32::Storage::FileSystem::FILE_FLAG_OPEN_REPARSE_POINT;
    // If the path was swapped for a reparse point after `verify_regular_file`
    // checked it, this opens the reparse point itself (which fails ordinary
    // reads) instead of silently following it to an attacker-controlled
    // target -- the same TOCTOU protection `O_NOFOLLOW` gives on Unix.
    fs::OpenOptions::new()
        .read(true)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)
}

#[cfg(not(any(unix, windows)))]
pub(super) fn open_no_follow(path: &Path) -> std::io::Result<File> {
    fs::OpenOptions::new().read(true).open(path)
}

/// Queries `(nNumberOfLinks, dwVolumeSerialNumber, file index)` for a path
/// without following a reparse point at the final component.
#[cfg(windows)]
fn windows_path_identity(path: &Path) -> std::io::Result<(u64, u64, u64)> {
    use std::os::windows::fs::OpenOptionsExt;
    use windows_sys::Win32::Storage::FileSystem::FILE_FLAG_OPEN_REPARSE_POINT;
    let file = fs::OpenOptions::new()
        .read(true)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)?;
    opened_file_identity(&file)
}

/// Queries `(nNumberOfLinks, dwVolumeSerialNumber, file index)` for an
/// already-open handle via `GetFileInformationByHandle`. Stable
/// `std::fs::Metadata` does not expose any of these on Windows
/// (`MetadataExt::number_of_links`/`volume_serial_number`/`file_index` are
/// nightly-only, gated behind the unstable `windows_by_handle` feature).
#[cfg(windows)]
fn opened_file_identity(file: &File) -> std::io::Result<(u64, u64, u64)> {
    use std::{mem::MaybeUninit, os::windows::io::AsRawHandle};
    use windows_sys::Win32::Storage::FileSystem::{
        GetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION,
    };
    let mut information = MaybeUninit::<BY_HANDLE_FILE_INFORMATION>::zeroed();
    // SAFETY: `file.as_raw_handle()` is a valid, open handle for the
    // lifetime of this call, and `information` is a correctly-sized,
    // zero-initialized out-buffer for `GetFileInformationByHandle`.
    let succeeded = unsafe {
        GetFileInformationByHandle(file.as_raw_handle() as isize, information.as_mut_ptr())
    };
    if succeeded == 0 {
        return Err(std::io::Error::last_os_error());
    }
    // SAFETY: `succeeded != 0` guarantees the API populated `information`.
    let information = unsafe { information.assume_init() };
    Ok((
        u64::from(information.nNumberOfLinks),
        u64::from(information.dwVolumeSerialNumber),
        (u64::from(information.nFileIndexHigh) << 32) | u64::from(information.nFileIndexLow),
    ))
}

pub(super) struct HashingReader<R> {
    inner: R,
    digest: Sha256,
    bytes: u64,
}

impl<R> HashingReader<R> {
    pub(super) fn new(inner: R) -> Self {
        Self {
            inner,
            digest: Sha256::new(),
            bytes: 0,
        }
    }

    pub(super) fn drain_to_eof(&mut self) -> Result<(), MaterializeError>
    where
        R: Read,
    {
        let mut buf = [0_u8; 8 * 1024];
        loop {
            let count = self.read(&mut buf).map_err(|_| MaterializeError::Io)?;
            if count == 0 {
                return Ok(());
            }
        }
    }

    pub(super) fn finalize(self) -> (u64, [u8; 32], R) {
        (self.bytes, self.digest.finalize().into(), self.inner)
    }
}

impl<R: Read> Read for HashingReader<R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let count = self.inner.read(buf)?;
        if count > 0 {
            self.digest.update(&buf[..count]);
            self.bytes = self.bytes.saturating_add(count as u64);
        }
        Ok(count)
    }
}

pub(super) fn hash_reader<R: Read>(reader: &mut R) -> Result<[u8; 32], MaterializeError> {
    let mut digest = Sha256::new();
    let mut buffer = [0_u8; 64 * 1024];
    loop {
        let count = reader.read(&mut buffer).map_err(|_| MaterializeError::Io)?;
        if count == 0 {
            break;
        }
        digest.update(&buffer[..count]);
    }
    Ok(digest.finalize().into())
}

pub(super) fn to_hex(bytes: &[u8; 32]) -> String {
    let mut out = String::with_capacity(64);
    for byte in bytes {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

pub(super) fn from_hex(value: &str) -> Option<[u8; 32]> {
    if value.len() != 64 {
        return None;
    }
    let mut out = [0_u8; 32];
    for (index, slot) in out.iter_mut().enumerate() {
        *slot = u8::from_str_radix(value.get(index * 2..index * 2 + 2)?, 16).ok()?;
    }
    Some(out)
}

fn probe_segment(mut file: File) -> Result<(RoleFormat, u64), MaterializeError> {
    file.seek(SeekFrom::Start(0))
        .map_err(|_| MaterializeError::Io)?;
    let reader = claxon::FlacReader::new(file).map_err(|_| MaterializeError::Decode)?;
    let info = reader.streaminfo();
    if info.sample_rate == 0 || info.channels == 0 || info.bits_per_sample == 0 {
        return Err(MaterializeError::InconsistentFormat);
    }
    let frames = info.samples.ok_or(MaterializeError::Decode)?;
    Ok((
        RoleFormat {
            sample_rate: info.sample_rate,
            channels: info.channels,
            bits_per_sample: info.bits_per_sample,
        },
        frames,
    ))
}

fn verify_and_probe_role(
    root: &Path,
    relative_paths: &[String],
    artifacts_by_path: &HashMap<&str, &ArtifactV1>,
) -> Result<(Vec<SegmentRecord>, RoleFormat, u64), MaterializeError> {
    let verified = voxi_storage::map_ordered_in_parallel(
        relative_paths,
        || MaterializeError::Io,
        |relative_path| {
            let artifact = artifacts_by_path
                .get(relative_path.as_str())
                .ok_or(MaterializeError::ForeignArtifact)?;
            let path = root.join(relative_path);
            let stat_meta = verify_regular_file(&path)?;
            if stat_meta.len != artifact.bytes {
                return Err(MaterializeError::SourceMutated);
            }
            let expected_sha256 =
                from_hex(&artifact.sha256).ok_or(MaterializeError::SourceMutated)?;
            let mut file = open_no_follow(&path).map_err(|_| MaterializeError::Io)?;
            verify_identity(&file, &stat_meta)?;
            let actual_sha256 = hash_reader(&mut file)?;
            if actual_sha256 != expected_sha256 {
                return Err(MaterializeError::SourceMutated);
            }
            let (segment_format, segment_frames) = probe_segment(file)?;
            Ok((
                SegmentRecord {
                    identity: stat_meta,
                    sha256: actual_sha256,
                },
                segment_format,
                segment_frames,
            ))
        },
    )?;
    let mut records = Vec::with_capacity(verified.len());
    let mut format: Option<RoleFormat> = None;
    let mut total_frames = 0_u64;
    for (record, segment_format, segment_frames) in verified {
        match &format {
            None => format = Some(segment_format),
            Some(existing) if *existing == segment_format => {}
            Some(_) => return Err(MaterializeError::InconsistentFormat),
        }
        total_frames = total_frames
            .checked_add(segment_frames)
            .ok_or(MaterializeError::Overflow)?;
        records.push(record);
    }
    let format = format.ok_or(MaterializeError::MissingTrack)?;
    Ok((records, format, total_frames))
}

pub(super) fn verify_segments_unchanged(
    root: &Path,
    relative_paths: &[String],
    records: &[SegmentRecord],
) -> Result<(), MaterializeError> {
    let pairs: Vec<_> = relative_paths.iter().zip(records).collect();
    voxi_storage::map_ordered_in_parallel(
        &pairs,
        || MaterializeError::Io,
        |(relative_path, record)| {
            let path = root.join(relative_path);
            let stat_meta = verify_regular_file(&path)?;
            if stat_meta != record.identity {
                return Err(MaterializeError::SourceMutated);
            }
            let mut file = open_no_follow(&path).map_err(|_| MaterializeError::Io)?;
            verify_identity(&file, &record.identity)?;
            let actual_sha256 = hash_reader(&mut file)?;
            if actual_sha256 != record.sha256 {
                return Err(MaterializeError::SourceMutated);
            }
            Ok(())
        },
    )?;
    Ok(())
}

pub(super) fn reopen_verified_artifact(
    final_dir: &Path,
    entry: &CanonicalArtifactV1,
    expected_name: &'static str,
) -> Result<MaterializedArtifact, MaterializeError> {
    if entry.relative_path != expected_name
        || entry.frames == 0
        || entry.channels == 0
        || entry.sample_rate == 0
    {
        return Err(MaterializeError::OutputCollision);
    }
    let path = final_dir.join(expected_name);
    let meta = verify_regular_file(&path).map_err(|_| MaterializeError::OutputCollision)?;
    if meta.len != entry.bytes {
        return Err(MaterializeError::OutputCollision);
    }
    let file = open_no_follow(&path).map_err(|_| MaterializeError::OutputCollision)?;
    verify_identity(&file, &meta).map_err(|_| MaterializeError::OutputCollision)?;
    let mut hashing = HashingReader::new(file);
    hashing
        .drain_to_eof()
        .map_err(|_| MaterializeError::OutputCollision)?;
    let (read_bytes, sha256, file) = hashing.finalize();
    verify_identity(&file, &meta).map_err(|_| MaterializeError::OutputCollision)?;
    if read_bytes != meta.len {
        return Err(MaterializeError::OutputCollision);
    }
    let expected_sha256 = from_hex(&entry.sha256).ok_or(MaterializeError::OutputCollision)?;
    if sha256 != expected_sha256 {
        return Err(MaterializeError::OutputCollision);
    }
    Ok(MaterializedArtifact {
        relative_path: expected_name,
        bytes: meta.len,
        sha256,
        frames: entry.frames,
        sample_rate: entry.sample_rate,
        channels: entry.channels,
    })
}

static CANDIDATE_SEQUENCE: AtomicU64 = AtomicU64::new(0);

pub(super) fn create_candidate_dir(
    output_parent: &Path,
    conversation_id: ConversationId,
) -> Result<PathBuf, MaterializeError> {
    let unique = format!(
        ".materialize-{}-{}-{}-{}.tmp",
        conversation_id,
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos(),
        CANDIDATE_SEQUENCE.fetch_add(1, Ordering::Relaxed),
    );
    let candidate = output_parent.join(unique);
    #[cfg_attr(not(unix), allow(unused_mut))]
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt as _;
        builder.mode(0o700);
    }
    builder
        .create(&candidate)
        .map_err(|_| MaterializeError::Io)?;
    Ok(candidate)
}

/// Canonical sources are read back by the upload client, which refuses any
/// file that is group- or world-reachable. Creating them private closes the
/// window in which a materialized recording is readable by another account.
pub(super) fn create_private_file(path: &Path) -> std::io::Result<File> {
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.mode(0o600);
    }
    options.open(path)
}
