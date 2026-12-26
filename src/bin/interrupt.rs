//! Each CLI process runs a single command. Only that process registers these
//! callbacks. Cleanup runs on the normal control path as owners leave scope.
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};

pub(super) static CANCELLED: AtomicBool = AtomicBool::new(false);
static FIRST_SIGNAL: AtomicU8 = AtomicU8::new(0);

pub(super) fn status() -> ExitCode {
    match FIRST_SIGNAL.load(Ordering::SeqCst) {
        0 => ExitCode::from(130),
        signal => ExitCode::from(128 + signal),
    }
}

#[cfg(not(unix))]
pub(super) fn install() -> Result<(), ctrlc::Error> {
    ctrlc::set_handler(|| CANCELLED.store(true, Ordering::Relaxed))
}

#[cfg(unix)]
fn uses_default(signal: libc::c_int) -> std::io::Result<bool> {
    let mut old = std::mem::MaybeUninit::<libc::sigaction>::uninit();
    // SAFETY: A null new action only queries the disposition. old is writable
    // and the handler field is read only after a successful query.
    unsafe {
        if libc::sigaction(signal, std::ptr::null(), old.as_mut_ptr()) != 0 {
            return Err(std::io::Error::last_os_error());
        }
        Ok((*old.as_ptr()).sa_sigaction == libc::SIG_DFL)
    }
}

#[cfg(unix)]
pub(super) fn install() -> std::io::Result<()> {
    for signal in [libc::SIGINT, libc::SIGTERM, libc::SIGHUP] {
        // In particular, preserve SIGHUP ignored by nohup.
        if !uses_default(signal)? {
            continue;
        }
        let action = move || {
            let _ =
                FIRST_SIGNAL.compare_exchange(0, signal as u8, Ordering::SeqCst, Ordering::SeqCst);
            CANCELLED.store(true, Ordering::SeqCst);
        };
        // SAFETY: Register before starting work or spawning threads. The
        // callback runs only lock-free atomics, with no allocation or I/O.
        unsafe { signal_hook_registry::register(signal, action) }?;
    }
    Ok(())
}
