use std::{
    fs::{File, OpenOptions},
    io::{self, Read},
    path::{Path, PathBuf},
};

use sha2::{Digest, Sha256};
use voxi_domain::{ArtifactV1, ConversationId, ManifestV1};

use crate::{segment::map_ordered_in_parallel, StorageError};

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
    let artifacts = map_ordered_in_parallel(
        &files,
        || StorageError::Io(io::Error::other("segment verification panicked")),
        |relative_path| verify_segment(&root, relative_path),
    )?;
    Ok(SealedConversation {
        root,
        manifest: ManifestV1::new(conversation_id, artifacts),
    })
}

pub struct HashingReader<R> {
    inner: R,
    digest: Sha256,
    bytes: u64,
}

impl<R> HashingReader<R> {
    pub fn new(inner: R) -> Self {
        Self {
            inner,
            digest: Sha256::new(),
            bytes: 0,
        }
    }

    pub fn drain_to_eof(&mut self) -> io::Result<()>
    where
        R: Read,
    {
        let mut buf = [0_u8; 8 * 1024];
        loop {
            let count = self.read(&mut buf)?;
            if count == 0 {
                return Ok(());
            }
        }
    }

    pub fn finalize(self) -> (u64, [u8; 32], R) {
        (self.bytes, self.digest.finalize().into(), self.inner)
    }

    pub fn finish_hex(self) -> (u64, String) {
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
/// is a regular file (and optionally has `nlink == 1`) before any bytes are read.
#[cfg(unix)]
pub fn open_regular_no_follow(path: &Path, check_single_link: bool) -> io::Result<File> {
    use std::os::unix::{
        fs::{MetadataExt, OpenOptionsExt},
        io::AsRawFd,
    };

    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)?;
    let meta = file.metadata()?;
    if !meta.file_type().is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "path is not a regular file",
        ));
    }
    if check_single_link && meta.nlink() != 1 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "path is not a single-linked regular file",
        ));
    }
    let fd = file.as_raw_fd();
    // SAFETY: `fd` is a valid open file descriptor owned by `file`.
    let flags = unsafe { libc::fcntl(fd, libc::F_GETFL) };
    if flags < 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: clearing `O_NONBLOCK` on a verified regular-file descriptor is valid.
    if unsafe { libc::fcntl(fd, libc::F_SETFL, flags & !libc::O_NONBLOCK) } < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(file)
}

#[cfg(windows)]
pub fn open_regular_no_follow(path: &Path, _check_single_link: bool) -> io::Result<File> {
    use std::os::windows::fs::{MetadataExt, OpenOptionsExt};

    const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0000_0400;

    let file = OpenOptions::new()
        .read(true)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)?;
    let meta = file.metadata()?;
    if !meta.file_type().is_file() || (meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT) != 0 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "path is not a regular file",
        ));
    }
    Ok(file)
}

#[cfg(not(any(unix, windows)))]
pub fn open_regular_no_follow(path: &Path, _check_single_link: bool) -> io::Result<File> {
    let file = File::open(path)?;
    let meta = file.metadata()?;
    if !meta.file_type().is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "path is not a regular file",
        ));
    }
    Ok(file)
}

fn open_segment_file(path: &Path, relative_path: &str) -> Result<File, StorageError> {
    match open_regular_no_follow(path, true) {
        Ok(file) => Ok(file),
        Err(error) => {
            #[cfg(unix)]
            if error.raw_os_error() == Some(libc::ELOOP) {
                return Err(StorageError::InvalidSegment(relative_path.to_string()));
            }
            if error.kind() == io::ErrorKind::InvalidInput {
                return Err(StorageError::InvalidSegment(relative_path.to_string()));
            }
            Err(error.into())
        }
    }
}

fn verify_segment(root: &Path, relative_path: &str) -> Result<ArtifactV1, StorageError> {
    let path = root.join(relative_path);
    let file = open_segment_file(&path, relative_path)?;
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
    let (bytes, sha256) = hashing.finish_hex();
    Ok(ArtifactV1 {
        relative_path: relative_path.to_string(),
        mime_type: "audio/flac".into(),
        bytes,
        sha256,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn workers() -> usize {
        std::thread::available_parallelism().map_or(1, std::num::NonZeroUsize::get)
    }

    fn panic_error() -> StorageError {
        StorageError::Io(io::Error::other("segment verification panicked"))
    }

    #[test]
    fn the_earliest_error_is_reported_even_when_a_later_worker_panics() {
        let items: Vec<usize> = (0..workers() * 2 + 2).collect();
        let last = items.len() - 1;
        let outcome = map_ordered_in_parallel(&items, panic_error, |&item| {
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
        let outcome = map_ordered_in_parallel(&items, panic_error, |&item| {
            if item == 1 {
                panic!("injected worker panic");
            }
            Ok(item)
        });
        assert!(matches!(outcome, Err(StorageError::Io(_))));
    }

    #[cfg(unix)]
    #[test]
    fn open_regular_no_follow_rejects_symlinks_and_hardlinks() {
        let tmp = tempfile::tempdir().unwrap();
        let regular = tmp.path().join("seg.flac");
        std::fs::write(&regular, b"hello").unwrap();

        let file = open_regular_no_follow(&regular, true).unwrap();
        let mut reader = HashingReader::new(file);
        reader.drain_to_eof().unwrap();
        let (bytes, digest, _) = reader.finalize();
        assert_eq!(bytes, 5);
        assert_eq!(digest.len(), 32);

        let sym = tmp.path().join("sym.flac");
        std::os::unix::fs::symlink(&regular, &sym).unwrap();
        assert!(open_regular_no_follow(&sym, true).is_err());
        assert!(matches!(
            open_segment_file(&sym, "sym.flac"),
            Err(StorageError::InvalidSegment(_))
        ));

        let hard = tmp.path().join("hard.flac");
        std::fs::hard_link(&regular, &hard).unwrap();
        assert!(open_regular_no_follow(&regular, true).is_err());
        assert!(open_regular_no_follow(&regular, false).is_ok());
        assert!(matches!(
            open_segment_file(&regular, "seg.flac"),
            Err(StorageError::InvalidSegment(_))
        ));
    }
}
