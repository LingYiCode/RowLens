//! Workspace selection and local filesystem probes. No path is included in
//! returned capacity readings.
use std::io;
use std::path::Path;

use crate::Result;

pub(crate) fn workspace(root: Option<&Path>) -> Result<tempfile::TempDir> {
    let mut builder = tempfile::Builder::new();
    builder.prefix("rowlens-");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        builder.permissions(std::fs::Permissions::from_mode(0o700));
    }
    if let Some(path) = root {
        return Ok(builder.tempdir_in(path)?);
    }
    // /tmp is often a RAM-backed filesystem on Linux. Honor explicit TMPDIR
    // first, and fall back to the system default if /var/tmp is unavailable.
    #[cfg(target_os = "linux")]
    if std::env::var_os("TMPDIR").is_none()
        && let Ok(dir) = builder.tempdir_in("/var/tmp")
    {
        return Ok(dir);
    }
    Ok(builder.tempdir()?)
}

/// Probe the same writable location a comparison would use. This creates
/// and removes one private, empty workspace. May block on network volumes.
pub fn temporary_space(root: Option<&Path>) -> Result<u64> {
    let probe = workspace(root)?;
    let bytes = available_space(probe.path())?;
    probe.close()?;
    Ok(bytes)
}

/// Bytes available to the caller on the volume containing this directory.
/// This synchronous reading is advisory. Other writers and quotas can affect
/// subsequent writes. Run it off the UI thread.
#[cfg(unix)]
pub fn available_space(directory: &Path) -> io::Result<u64> {
    let info = rustix::fs::statvfs(directory)?;
    let unit = if info.f_frsize != 0 {
        info.f_frsize
    } else {
        info.f_bsize
    };
    info.f_bavail
        .checked_mul(unit)
        .filter(|_| unit != 0)
        .ok_or_else(|| io::Error::other("无法确定文件系统可用空间"))
}

/// Bytes available to the caller, taking per-user quotas into account.
/// This synchronous query may block. Run it off the UI thread.
#[cfg(windows)]
pub fn available_space(directory: &Path) -> io::Result<u64> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;

    let mut name: Vec<u16> = directory.as_os_str().encode_wide().collect();
    if name.is_empty() || name.contains(&0) {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    // UNC paths must have a trailing backslash.
    if !name.ends_with(&[b'\\' as u16]) && !name.ends_with(&[b'/' as u16]) {
        name.push(b'\\' as u16);
    }
    name.push(0);
    let mut bytes = 0;
    // SAFETY: name is NUL-terminated UTF-16. Only the caller-available output
    // is requested and points to a valid u64 for the duration of the call.
    let success = unsafe {
        GetDiskFreeSpaceExW(
            name.as_ptr(),
            &mut bytes,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    };
    if success == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(bytes)
}

#[cfg(not(any(unix, windows)))]
pub fn available_space(_: &Path) -> io::Result<u64> {
    Err(io::ErrorKind::Unsupported.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn probes_an_explicit_location_without_touching_neighboring_files() {
        let root = tempfile::tempdir().unwrap();
        let folder = root.path().join("工作 空间");
        std::fs::create_dir(&folder).unwrap();
        let keep = folder.join("rowlens-unrelated");
        std::fs::write(&keep, "untouched").unwrap();
        available_space(&folder).unwrap();
        temporary_space(Some(&folder)).unwrap();
        assert_eq!(std::fs::read_to_string(keep).unwrap(), "untouched");
        assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 1);
    }

    #[test]
    fn an_invalid_explicit_location_does_not_fall_back_to_a_different_disk() {
        let root = tempfile::tempdir().unwrap();
        let missing = root.path().join("missing");
        assert!(available_space(&missing).is_err());
        assert!(temporary_space(Some(&missing)).is_err());
        assert!(!missing.exists());
        assert!(available_space(&root.path().join("\0invalid")).is_err());
    }
}
