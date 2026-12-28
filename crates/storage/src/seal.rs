use std::{
    fs::{File, OpenOptions},
    io::{self, Read},
    path::{Path, PathBuf},
};

use sha2::{Digest, Sha256};
use voxi_domain::{ArtifactV1, ConversationId, ManifestV1};

use crate::StorageError;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SealedConversation {
    pub root: PathBuf,
    pub manifest: ManifestV1,
}

pub(crate) fn seal(
    root: PathBuf,
    conversation_id: ConversationId,
    files: Vec<String>,
) -> Result<SealedConversation, StorageError> {
    // Verifying a segment is independent of every other segment, and sealing
    // a long recording verifies hundreds of them, so they are spread over the
    // available cores. Results keep the input order, and so does the first
    // error reported.
    let artifacts =
        map_ordered_in_parallel(&files, |relative_path| verify_segment(&root, relative_path))?;
    Ok(SealedConversation {
        root,
        manifest: ManifestV1::new(conversation_id, artifacts),
    })
}

struct HashingReader<R> {
    inner: R,
    digest: Sha256,
    bytes: u64,
}

impl<R> HashingReader<R> {
    fn new(inner: R) -> Self {
        Self {
            inner,
            digest: Sha256::new(),
            bytes: 0,
        }
    }

    fn finish(self) -> (u64, String) {
        (self.bytes, format!("{:x}", self.digest.finalize()))
    }
}

impl<R: Read> Read for HashingReader<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let count = self.inner.read(buf)?;
        if count > 0 {
            self.digest.update(&buf[..count]);
            self.bytes = self.bytes.saturating_add(count as u64);
        }
        Ok(count)
    }
}

/// Opens `path` once without following symlinks/reparse points and without
/// blocking on FIFOs, verifying via `fstat` on the opened descriptor that it
/// is a regular file before any bytes are read.
#[cfg(unix)]
fn open_regular_no_follow(path: &Path, relative_path: &str) -> Result<File, StorageError> {
    use std::ffi::c_int;
    use std::os::unix::{fs::OpenOptionsExt, io::AsRawFd};

    #[cfg(any(
        target_vendor = "apple",
        target_os = "freebsd",
        target_os = "openbsd",
        target_os = "netbsd",
        target_os = "dragonfly"
    ))]
    const O_NONBLOCK: c_int = 0x0004;
    #[cfg(all(
        target_os = "linux",
        any(
            target_arch = "x86_64",
            target_arch = "x86",
            target_arch = "aarch64",
            target_arch = "arm",
            target_arch = "riscv64",
            target_arch = "riscv32",
            target_arch = "powerpc64",
            target_arch = "powerpc",
            target_arch = "s390x",
            target_arch = "loongarch64"
        )
    ))]
    const O_NONBLOCK: c_int = 0x0800;

    #[cfg(any(
        target_vendor = "apple",
        target_os = "freebsd",
        target_os = "openbsd",
        target_os = "netbsd",
        target_os = "dragonfly"
    ))]
    const O_NOFOLLOW: c_int = 0x0100;
    #[cfg(all(
        target_os = "linux",
        any(
            target_arch = "aarch64",
            target_arch = "arm",
            target_arch = "powerpc64",
            target_arch = "powerpc"
        )
    ))]
    const O_NOFOLLOW: c_int = 0x8000;
    #[cfg(all(
        target_os = "linux",
        any(
            target_arch = "x86_64",
            target_arch = "x86",
            target_arch = "riscv64",
            target_arch = "riscv32",
            target_arch = "s390x",
            target_arch = "loongarch64"
        )
    ))]
    const O_NOFOLLOW: c_int = 0x20000;

    #[cfg(any(
        target_vendor = "apple",
        target_os = "freebsd",
        target_os = "openbsd",
        target_os = "netbsd",
        target_os = "dragonfly"
    ))]
    const ELOOP: i32 = 62;
    #[cfg(target_os = "linux")]
    const ELOOP: i32 = 40;

    const F_GETFL: c_int = 3;
    const F_SETFL: c_int = 4;

    extern "C" {
        fn fcntl(fd: c_int, cmd: c_int, ...) -> c_int;
    }

    let file = match OpenOptions::new()
        .read(true)
        .custom_flags(O_NOFOLLOW | O_NONBLOCK)
        .open(path)
    {
        Ok(file) => file,
        Err(error) if error.raw_os_error() == Some(ELOOP) => {
            return Err(StorageError::InvalidSegment(relative_path.to_string()));
        }
        Err(error) => return Err(error.into()),
    };
    let meta = file.metadata()?;
    if !meta.file_type().is_file() {
        return Err(StorageError::InvalidSegment(relative_path.to_string()));
    }
    let fd = file.as_raw_fd();
    // SAFETY: `fd` is a valid open file descriptor owned by `file`.
    let flags = unsafe { fcntl(fd, F_GETFL) };
    if flags < 0 {
        return Err(io::Error::last_os_error().into());
    }
    // SAFETY: clearing `O_NONBLOCK` on a verified regular-file descriptor is valid.
    if unsafe { fcntl(fd, F_SETFL, flags & !O_NONBLOCK) } < 0 {
        return Err(io::Error::last_os_error().into());
    }
    Ok(file)
}

#[cfg(windows)]
fn open_regular_no_follow(path: &Path, relative_path: &str) -> Result<File, StorageError> {
    use std::os::windows::fs::{MetadataExt, OpenOptionsExt};

    const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0000_0400;

    let file = OpenOptions::new()
        .read(true)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)?;
    let meta = file.metadata()?;
    if !meta.file_type().is_file() || (meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT) != 0 {
        return Err(StorageError::InvalidSegment(relative_path.to_string()));
    }
    Ok(file)
}

#[cfg(not(any(unix, windows)))]
fn open_regular_no_follow(path: &Path, relative_path: &str) -> Result<File, StorageError> {
    let file = File::open(path)?;
    let meta = file.metadata()?;
    if !meta.file_type().is_file() {
        return Err(StorageError::InvalidSegment(relative_path.to_string()));
    }
    Ok(file)
}

fn verify_segment(root: &Path, relative_path: &str) -> Result<ArtifactV1, StorageError> {
    let path = root.join(relative_path);
    let file = open_regular_no_follow(&path, relative_path)?;
    let invalid = || StorageError::InvalidSegment(relative_path.to_string());
    // Single-open decode + SHA-256: the exact bytes decoded by `claxon` are hashed.
    let mut decoder = claxon::FlacReader::new(HashingReader::new(file)).map_err(|_| invalid())?;
    let info = decoder.streaminfo();
    let expected_frames = info.samples.ok_or_else(invalid)?;
    if expected_frames == 0 || info.channels == 0 || info.sample_rate == 0 {
        return Err(invalid());
    }
    let channels = u64::from(info.channels);
    let max_block_size = u64::from(info.max_block_size.max(1));
    let mut decoded_samples = 0_u64;
    for sample in decoder.samples() {
        sample.map_err(|_| invalid())?;
        decoded_samples = decoded_samples.checked_add(1).ok_or_else(invalid)?;
    }
    if decoded_samples % channels != 0 {
        return Err(invalid());
    }
    let decoded_frames = decoded_samples / channels;
    // `flacenc` may zero-pad the final fixed-size block by at most `max_block_size - 1`
    // frames beyond `streaminfo.samples`, so decoded frames must cover all declared
    // frames without exceeding a single padded final block.
    if decoded_frames < expected_frames
        || decoded_frames >= expected_frames.saturating_add(max_block_size)
    {
        return Err(invalid());
    }
    let mut hashing = decoder.into_inner();
    let mut trailing = [0_u8; 64];
    if hashing.read(&mut trailing)? != 0 {
        return Err(invalid());
    }
    let (bytes, sha256) = hashing.finish();
    Ok(ArtifactV1 {
        relative_path: relative_path.to_string(),
        mime_type: "audio/flac".into(),
        bytes,
        sha256,
    })
}

/// Applies `check` to every item on the available cores and returns the
/// results in input order. Every worker is joined before anything is
/// reported, so a later worker's panic can never escape; a panic becomes an
/// error, and the earliest failing item's error wins.
fn map_ordered_in_parallel<I: Sync, T: Send>(
    items: &[I],
    check: impl Fn(&I) -> Result<T, StorageError> + Sync,
) -> Result<Vec<T>, StorageError> {
    let workers = std::thread::available_parallelism().map_or(1, std::num::NonZeroUsize::get);
    let per_worker = items.len().div_ceil(workers).max(1);
    let outcomes: Vec<_> = std::thread::scope(|scope| {
        let check = &check;
        let handles: Vec<_> = items
            .chunks(per_worker)
            .map(|chunk| {
                scope.spawn(move || chunk.iter().map(check).collect::<Result<Vec<_>, _>>())
            })
            .collect();
        handles.into_iter().map(|handle| handle.join()).collect()
    });
    let mut results = Vec::with_capacity(items.len());
    for outcome in outcomes {
        let verified = outcome.map_err(|_| {
            StorageError::Io(std::io::Error::other("segment verification panicked"))
        })?;
        results.extend(verified?);
    }
    Ok(results)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn workers() -> usize {
        std::thread::available_parallelism().map_or(1, std::num::NonZeroUsize::get)
    }

    #[test]
    fn the_earliest_error_is_reported_even_when_a_later_worker_panics() {
        let items: Vec<usize> = (0..workers() * 2 + 2).collect();
        let last = items.len() - 1;
        let outcome = map_ordered_in_parallel(&items, |&item| {
            if item == 0 {
                // Let the later worker reach its panic before this error returns.
                std::thread::sleep(std::time::Duration::from_millis(50));
                Err(StorageError::InvalidSegment("first".into()))
            } else if item == last {
                panic!("injected worker panic");
            } else {
                Ok(item)
            }
        });
        assert!(matches!(outcome, Err(StorageError::InvalidSegment(ref name)) if name == "first"));
    }

    #[test]
    fn a_panicking_worker_is_reported_as_an_error() {
        let items: Vec<usize> = (0..workers() * 2 + 2).collect();
        let outcome = map_ordered_in_parallel(&items, |&item| {
            if item == 1 {
                panic!("injected worker panic");
            }
            Ok(item)
        });
        assert!(matches!(outcome, Err(StorageError::Io(_))));
    }
}
