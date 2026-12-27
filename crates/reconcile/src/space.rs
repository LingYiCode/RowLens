//! Workspace selection and local filesystem probes. No path is included in
//! returned capacity readings.
use std::io;
use std::path::Path;

use crate::Result;

/// Create a unique workspace. Explicit locations are never substituted.
/// Dropping the returned guard removes only this workspace and its contents.
pub fn workspace(root: Option<&Path>) -> Result<tempfile::TempDir> {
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
    #[cfg(windows)]
    {
        // Windows resolves TMP/TEMP without checking whether the directory
        // exists or allows writes. Never change process-wide environment
        // variables, create the specified parent, or use the current directory.
        let system = writable_workspace(&builder, &std::env::temp_dir());
        user_fallback(&builder, system, dirs::cache_dir)
    }
    #[cfg(not(windows))]
    Ok(builder.tempdir()?)
}

#[cfg(any(windows, test))]
fn writable_workspace(
    builder: &tempfile::Builder<'_, '_>,
    root: &Path,
) -> io::Result<tempfile::TempDir> {
    if !root.is_absolute() {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let dir = builder.tempdir_in(root)?;
    // An ACL may allow directory creation but disallow creating files in it.
    drop(tempfile::tempfile_in(dir.path())?);
    Ok(dir)
}

#[cfg(any(windows, test))]
fn user_fallback(
    builder: &tempfile::Builder<'_, '_>,
    system: io::Result<tempfile::TempDir>,
    local: impl FnOnce() -> Option<std::path::PathBuf>,
) -> Result<tempfile::TempDir> {
    match system {
        Ok(dir) => Ok(dir),
        // Never silently move a large job when the selected volume fills up.
        Err(error) if crate::storage_full(&error) => Err(error.into()),
        Err(error) => {
            let root = local().ok_or(error)?;
            Ok(writable_workspace(builder, &root)?)
        }
    }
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
    fn invalid_or_denied_defaults_recover_only_inside_the_user_folder() {
        let root = tempfile::tempdir().unwrap();
        let file = root.path().join("已有文件");
        std::fs::write(&file, "preserve").unwrap();
        let builder = tempfile::Builder::new();
        for invalid in [
            writable_workspace(&builder, &file),
            writable_workspace(&builder, &root.path().join("missing")),
            writable_workspace(&builder, Path::new("relative")),
            Err(io::ErrorKind::PermissionDenied.into()),
        ] {
            let dir = user_fallback(&builder, invalid, || Some(root.path().to_owned())).unwrap();
            assert_eq!(dir.path().parent(), Some(root.path()));
            std::fs::write(dir.path().join("sample"), "temporary").unwrap();
            drop(dir);
            assert_eq!(std::fs::read_dir(root.path()).unwrap().count(), 1);
        }
        assert_eq!(std::fs::read_to_string(file).unwrap(), "preserve");
    }

    #[test]
    fn valid_or_full_workspaces_do_not_consult_a_fallback() {
        let builder = tempfile::Builder::new();
        let default_dir = tempfile::tempdir().unwrap();
        user_fallback(&builder, Ok(default_dir), || unreachable!()).unwrap();
        for kind in [io::ErrorKind::StorageFull, io::ErrorKind::QuotaExceeded] {
            let error = user_fallback(&builder, Err(kind.into()), || unreachable!()).unwrap_err();
            assert!(crate::storage_full(&error));
        }
        assert!(user_fallback(&builder, Err(io::ErrorKind::NotFound.into()), || None).is_err());
    }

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
