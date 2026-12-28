use std::{
    io,
    path::{Path, PathBuf},
    sync::Arc,
};

pub const GIB: u64 = 1024 * 1024 * 1024;
pub const MIB: u64 = 1024 * 1024;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DiskBudgetState {
    Healthy,
    Warning,
    Stop,
}

/// Policy intentionally uses strict lower-than comparisons at both thresholds.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DiskBudget {
    pub free_bytes: u64,
}

pub trait FreeSpaceProvider {
    fn free_bytes(&self) -> io::Result<u64>;
}

impl<T: FreeSpaceProvider + ?Sized> FreeSpaceProvider for &T {
    fn free_bytes(&self) -> io::Result<u64> {
        (**self).free_bytes()
    }
}

impl<T: FreeSpaceProvider + ?Sized> FreeSpaceProvider for Arc<T> {
    fn free_bytes(&self) -> io::Result<u64> {
        (**self).free_bytes()
    }
}

/// Queries available free disk space for a path using native OS primitives
/// (`statvfs` on Unix, `GetDiskFreeSpaceExW` on Windows).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SystemFreeSpaceProvider {
    path: PathBuf,
}

impl SystemFreeSpaceProvider {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl FreeSpaceProvider for SystemFreeSpaceProvider {
    fn free_bytes(&self) -> io::Result<u64> {
        query_available_bytes(&self.path)
    }
}

#[cfg(unix)]
fn query_available_bytes(path: &Path) -> io::Result<u64> {
    use std::ffi::{c_char, c_int, c_ulong, CString};
    use std::os::unix::ffi::OsStrExt;

    #[cfg(target_vendor = "apple")]
    type FsBlkCnt = std::ffi::c_uint;
    #[cfg(target_vendor = "apple")]
    type FsFilCnt = std::ffi::c_uint;

    #[cfg(all(
        not(target_vendor = "apple"),
        target_os = "linux",
        target_pointer_width = "32",
        not(target_env = "musl")
    ))]
    type FsBlkCnt = c_ulong;
    #[cfg(all(
        not(target_vendor = "apple"),
        target_os = "linux",
        target_pointer_width = "32",
        not(target_env = "musl")
    ))]
    type FsFilCnt = c_ulong;

    #[cfg(not(any(
        target_vendor = "apple",
        all(
            target_os = "linux",
            target_pointer_width = "32",
            not(target_env = "musl")
        )
    )))]
    type FsBlkCnt = u64;
    #[cfg(not(any(
        target_vendor = "apple",
        all(
            target_os = "linux",
            target_pointer_width = "32",
            not(target_env = "musl")
        )
    )))]
    type FsFilCnt = u64;

    #[repr(C)]
    struct Statvfs {
        f_bsize: c_ulong,
        f_frsize: c_ulong,
        f_blocks: FsBlkCnt,
        f_bfree: FsBlkCnt,
        f_bavail: FsBlkCnt,
        f_files: FsFilCnt,
        f_ffree: FsFilCnt,
        f_favail: FsFilCnt,
        f_fsid: c_ulong,
        #[cfg(all(target_os = "linux", target_pointer_width = "32"))]
        _pad32: c_int,
        f_flag: c_ulong,
        f_namemax: c_ulong,
        // Generous trailing spare words absorb platform-specific trailing fields
        // (e.g. Linux `__f_spare: [c_int; 6]`) without overflowing the stack buffer.
        _spare: [u64; 8],
    }

    extern "C" {
        fn statvfs(path: *const c_char, buf: *mut Statvfs) -> c_int;
    }

    let c_path = CString::new(path.as_os_str().as_bytes())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "path contains interior NUL"))?;
    let mut stat = std::mem::MaybeUninit::<Statvfs>::zeroed();
    // SAFETY: `c_path` is a NUL-terminated C string and `stat` is a properly
    // aligned, zero-initialized out-buffer matching the platform's `struct statvfs`.
    let rc = unsafe { statvfs(c_path.as_ptr(), stat.as_mut_ptr()) };
    if rc != 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: `statvfs` returned 0, so `stat` has been initialized by the OS.
    let stat = unsafe { stat.assume_init() };
    #[allow(clippy::unnecessary_cast)]
    let block_size = if stat.f_frsize != 0 {
        stat.f_frsize as u64
    } else {
        stat.f_bsize as u64
    };
    #[allow(clippy::unnecessary_cast)]
    Ok((stat.f_bavail as u64).saturating_mul(block_size))
}

#[cfg(windows)]
fn query_available_bytes(path: &Path) -> io::Result<u64> {
    use std::os::windows::ffi::OsStrExt;

    #[link(name = "kernel32")]
    extern "system" {
        fn GetDiskFreeSpaceExW(
            lp_directory_name: *const u16,
            lp_free_bytes_available_to_caller: *mut u64,
            lp_total_number_of_bytes: *mut u64,
            lp_total_number_of_free_bytes: *mut u64,
        ) -> i32;
    }

    let wide: Vec<u16> = path
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let mut free_available: u64 = 0;
    // SAFETY: `wide` is a NUL-terminated UTF-16 string and `free_available` is
    // a valid writable `u64` out-parameter.
    let ok = unsafe {
        GetDiskFreeSpaceExW(
            wide.as_ptr(),
            &mut free_available,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    };
    if ok != 0 {
        Ok(free_available)
    } else {
        Err(io::Error::last_os_error())
    }
}

#[cfg(not(any(unix, windows)))]
fn query_available_bytes(_path: &Path) -> io::Result<u64> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "free space query is unsupported on this platform",
    ))
}

impl DiskBudget {
    pub const WARNING_BYTES: u64 = 5 * GIB;
    pub const STOP_BYTES: u64 = 512 * MIB;
    pub fn new(free_bytes: u64) -> Self {
        Self { free_bytes }
    }
    pub fn state(self) -> DiskBudgetState {
        if self.free_bytes < Self::STOP_BYTES {
            DiskBudgetState::Stop
        } else if self.free_bytes < Self::WARNING_BYTES {
            DiskBudgetState::Warning
        } else {
            DiskBudgetState::Healthy
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn literal_budget_boundaries_are_stable() {
        assert_eq!(
            DiskBudget::new(5 * GIB - 1).state(),
            DiskBudgetState::Warning
        );
        assert_eq!(DiskBudget::new(5 * GIB).state(), DiskBudgetState::Healthy);
        assert_eq!(
            DiskBudget::new(512 * MIB - 1).state(),
            DiskBudgetState::Stop
        );
        assert_eq!(DiskBudget::new(512 * MIB).state(), DiskBudgetState::Warning);
    }

    #[test]
    fn system_free_space_provider_queries_real_directory() {
        let dir = tempfile::tempdir().unwrap();
        let provider = SystemFreeSpaceProvider::new(dir.path());
        assert_eq!(provider.path(), dir.path());
        let free = provider.free_bytes().unwrap();
        assert!(free > 0);
    }

    #[test]
    fn system_free_space_provider_errors_on_missing_path() {
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("does-not-exist");
        let provider = SystemFreeSpaceProvider::new(missing);
        assert!(provider.free_bytes().is_err());
    }
}
