//! Only one Hawkbyte window/tray per Windows session, via a named mutex.

use windows::core::PCWSTR;
use windows::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, HANDLE};
use windows::Win32::System::Threading::CreateMutexW;

use crate::error::WinError;

/// Holds the mutex for as long as it lives.
pub struct Guard(HANDLE);

// SAFETY: a mutex HANDLE is just a kernel object reference; closing it from another thread is fine.
unsafe impl Send for Guard {}

impl Drop for Guard {
    fn drop(&mut self) {
        // SAFETY: the handle came from CreateMutexW and is closed exactly once.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

/// Take the instance lock named `name` (letters, digits, '-', '_' only).
pub fn acquire(name: &str) -> Result<Guard, WinError> {
    if name.is_empty()
        || name.len() > 64
        || !name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
    {
        return Err(WinError::Invalid(
            "instance name must be 1-64 letters, digits, '-' or '_'",
        ));
    }
    let full: Vec<u16> = format!("Local\\{name}")
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    // SAFETY: `full` is a NUL-terminated UTF-16 string that outlives the call.
    let handle = unsafe { CreateMutexW(None, true, PCWSTR(full.as_ptr())) }.map_err(|e| {
        WinError::api(
            "CreateMutexW",
            u32::try_from(e.code().0 & 0xffff).unwrap_or(0),
        )
    })?;
    // SAFETY: reads the calling thread's last error immediately after CreateMutexW.
    if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
        // SAFETY: we own this handle and will not use it again.
        let _ = unsafe { CloseHandle(handle) };
        return Err(WinError::AlreadyRunning);
    }
    Ok(Guard(handle))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn name(tag: &str) -> String {
        format!("HawkbyteTest-{tag}-{}", std::process::id())
    }

    #[test]
    fn second_acquire_fails_until_first_is_dropped() {
        let n = name("si");
        let first = acquire(&n).unwrap();
        assert_eq!(acquire(&n).err(), Some(WinError::AlreadyRunning));
        drop(first);
        assert!(acquire(&n).is_ok(), "lock is free again after drop");
    }

    #[test]
    fn different_names_do_not_conflict() {
        let a = acquire(&name("a")).unwrap();
        let b = acquire(&name("b")).unwrap();
        drop((a, b));
    }

    #[test]
    fn rejects_bad_names() {
        assert!(matches!(acquire(""), Err(WinError::Invalid(_))));
        assert!(matches!(acquire("a b"), Err(WinError::Invalid(_))));
        assert!(matches!(acquire("a\\b"), Err(WinError::Invalid(_))));
        assert!(matches!(
            acquire(&"x".repeat(65)),
            Err(WinError::Invalid(_))
        ));
    }
}
