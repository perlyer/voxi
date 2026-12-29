use std::{
    fs::{self, OpenOptions},
    io::{self, Write},
    path::Path,
};

#[derive(Debug)]
pub enum StorageError {
    Io(io::Error),
    Json(serde_json::Error),
    InvalidSegment(String),
    Encode(String),
    InvalidPcmFormat(String),
    Stopped,
}

impl std::fmt::Display for StorageError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(e) => write!(f, "storage I/O error: {e}"),
            Self::Json(e) => write!(f, "storage journal error: {e}"),
            Self::InvalidSegment(p) => write!(f, "invalid published segment: {p}"),
            Self::Encode(e) => write!(f, "FLAC encoding error: {e}"),
            Self::InvalidPcmFormat(e) => write!(f, "invalid canonical PCM format: {e}"),
            Self::Stopped => write!(f, "recording was stopped by disk budget"),
        }
    }
}
impl std::error::Error for StorageError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(e) => Some(e),
            Self::Json(e) => Some(e),
            Self::InvalidSegment(_) => None,
            Self::Encode(_) => None,
            Self::InvalidPcmFormat(_) | Self::Stopped => None,
        }
    }
}
impl From<serde_json::Error> for StorageError {
    fn from(value: serde_json::Error) -> Self {
        Self::Json(value)
    }
}

/// Operations whose durability semantics are injectable in tests.
pub trait DurableFs {
    fn sync_file(&self, path: &Path) -> io::Result<()>;
    fn sync_dir(&self, path: &Path) -> io::Result<()>;
    fn atomic_rename(&self, from: &Path, to: &Path) -> io::Result<()>;
    /// Creates or truncates a private staging file with the given contents.
    fn write_file(&self, path: &Path, contents: &[u8]) -> io::Result<()> {
        let mut options = OpenOptions::new();
        options.write(true).create(true).truncate(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt as _;
            options.mode(0o600);
        }
        let mut file = options.open(path)?;
        file.write_all(contents)
    }
    /// The journal entry is appended only after the final file and its parent directory are durable.
    fn append_journal(&self, path: &Path, line: &[u8]) -> io::Result<()> {
        let mut options = OpenOptions::new();
        options.create(true).append(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt as _;
            options.mode(0o600);
        }
        let mut file = options.open(path)?;
        file.write_all(line)
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct StdDurableFs;
impl DurableFs for StdDurableFs {
    fn sync_file(&self, path: &Path) -> io::Result<()> {
        sync_file(path)
    }
    fn sync_dir(&self, path: &Path) -> io::Result<()> {
        sync_directory(path)
    }
    fn atomic_rename(&self, from: &Path, to: &Path) -> io::Result<()> {
        fs::rename(from, to)
    }
}

/// Flush file contents. On Windows, `FlushFileBuffers` requires write access, so a
/// read-only open returns `PermissionDenied`.
#[cfg(not(windows))]
pub fn sync_file(path: &Path) -> io::Result<()> {
    OpenOptions::new().read(true).open(path)?.sync_all()
}

#[cfg(windows)]
pub fn sync_file(path: &Path) -> io::Result<()> {
    OpenOptions::new()
        .read(true)
        .write(true)
        .open(path)?
        .sync_all()
}

/// Flush directory metadata. On Windows, opening a directory requires
/// `FILE_FLAG_BACKUP_SEMANTICS` or `File::open` returns `PermissionDenied`.
/// `FlushFileBuffers` also needs write access on the directory handle.
#[cfg(not(windows))]
pub fn sync_directory(path: &Path) -> io::Result<()> {
    fs::File::open(path)?.sync_all()
}

#[cfg(windows)]
pub fn sync_directory(path: &Path) -> io::Result<()> {
    use std::os::windows::fs::OpenOptionsExt;

    const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
    const ERROR_INVALID_FUNCTION: i32 = 1;
    let dir = OpenOptions::new()
        .read(true)
        .write(true)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
        .open(path)?;
    match dir.sync_all() {
        Ok(()) => Ok(()),
        // FAT32/exFAT and some SMB-redirected directories do not support FlushFileBuffers on dir handles.
        Err(err) if err.raw_os_error() == Some(ERROR_INVALID_FUNCTION) => Ok(()),
        Err(err) => Err(err),
    }
}

/// Splits `items` into at most `workers` contiguous chunks, applies `work`
/// (with each item's index) on its own thread per chunk, and returns the
/// results in input order. Every worker is joined before anything is
/// reported, so a later worker's panic can never escape; a panic becomes
/// `panic_error()`, and the earliest failing chunk's first error wins.
pub fn map_indexed_in_parallel<I: Sync, T: Send, E: Send>(
    items: &[I],
    workers: usize,
    panic_error: impl Fn() -> E,
    work: impl Fn(usize, &I) -> Result<T, E> + Sync,
) -> Result<Vec<T>, E> {
    let per_worker = items.len().div_ceil(workers.max(1)).max(1);
    let outcomes: Vec<_> = std::thread::scope(|scope| {
        let work = &work;
        let handles: Vec<_> = items
            .chunks(per_worker)
            .enumerate()
            .map(|(chunk, chunk_items)| {
                scope.spawn(move || {
                    chunk_items
                        .iter()
                        .enumerate()
                        .map(|(index, item)| work(chunk * per_worker + index, item))
                        .collect::<Result<Vec<_>, _>>()
                })
            })
            .collect();
        handles.into_iter().map(|handle| handle.join()).collect()
    });
    let mut results = Vec::with_capacity(items.len());
    for outcome in outcomes {
        let chunk_results = outcome.map_err(|_| panic_error())?;
        results.extend(chunk_results?);
    }
    Ok(results)
}

/// Applies `check` to every item on the available cores. Results keep the
/// input order, and the error reported is the one of the earliest failing
/// item, exactly as a sequential pass would report it.
pub fn map_ordered_in_parallel<I: Sync, T: Send, E: Send>(
    items: &[I],
    panic_error: impl Fn() -> E,
    check: impl Fn(&I) -> Result<T, E> + Sync,
) -> Result<Vec<T>, E> {
    let workers = std::thread::available_parallelism().map_or(1, std::num::NonZeroUsize::get);
    map_indexed_in_parallel(items, workers, panic_error, |_, item| check(item))
}

pub(super) fn create_private_spool_dir(spool_root: &Path, conv_root: &Path) -> io::Result<()> {
    fs::create_dir_all(spool_root)?;
    #[cfg_attr(not(unix), allow(unused_mut))]
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt as _;
        builder.mode(0o700);
    }
    match builder.create(conv_root) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt as _;
                fs::set_permissions(conv_root, fs::Permissions::from_mode(0o700))?;
            }
            Ok(())
        }
        Err(error) => Err(error),
    }
}
