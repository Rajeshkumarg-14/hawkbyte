//! A named, per-session event: lets a second launch of Hawkbyte ask the running one to show its
//! window instead of silently doing nothing.

use windows::core::PCWSTR;
use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0};
use windows::Win32::System::Threading::{
    CreateEventW, OpenEventW, SetEvent, WaitForSingleObject, EVENT_MODIFY_STATE,
};

use crate::error::WinError;

fn full_name(name: &str) -> Result<Vec<u16>, WinError> {
    if name.is_empty()
        || name.len() > 64
        || !name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
    {
        return Err(WinError::Invalid(
            "signal name must be 1-64 letters, digits, '-' or '_'",
        ));
    }
    Ok(format!("Local\\{name}")
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect())
}

/// The receiving side. Owns the event for as long as it lives.
pub struct Listener(HANDLE);

// SAFETY: an event HANDLE is a kernel object reference that may be waited on from any thread.
unsafe impl Send for Listener {}

impl Listener {
    pub fn create(name: &str) -> Result<Self, WinError> {
        let full = full_name(name)?;
        // SAFETY: `full` is a NUL-terminated UTF-16 string that outlives the call; auto-reset,
        // initially not signalled.
        let h =
            unsafe { CreateEventW(None, false, false, PCWSTR(full.as_ptr())) }.map_err(|e| {
                WinError::api(
                    "CreateEventW",
                    u32::try_from(e.code().0 & 0xffff).unwrap_or(0),
                )
            })?;
        Ok(Self(h))
    }

    /// Wait up to `timeout_ms` for a signal. Returns true if one arrived.
    pub fn wait(&self, timeout_ms: u32) -> bool {
        // SAFETY: valid event handle owned by `self`.
        unsafe { WaitForSingleObject(self.0, timeout_ms) == WAIT_OBJECT_0 }
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        // SAFETY: the handle is closed exactly once.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

/// Signal a running listener. Returns false if nobody is listening.
pub fn notify(name: &str) -> bool {
    let Ok(full) = full_name(name) else {
        return false;
    };
    // SAFETY: `full` is a NUL-terminated UTF-16 string that outlives the call.
    let Ok(h) = (unsafe { OpenEventW(EVENT_MODIFY_STATE, false, PCWSTR(full.as_ptr())) }) else {
        return false;
    };
    // SAFETY: `h` is a valid handle opened above and closed right after.
    let ok = unsafe { SetEvent(h) }.is_ok();
    // SAFETY: closes the handle opened above, exactly once.
    let _ = unsafe { CloseHandle(h) };
    ok
}

#[cfg(test)]
mod tests {
    use super::*;

    fn name(tag: &str) -> String {
        format!("HawkbyteSignalTest-{tag}-{}", std::process::id())
    }

    #[test]
    fn a_signal_wakes_the_listener_once() {
        let n = name("a");
        let l = Listener::create(&n).unwrap();
        assert!(!l.wait(20), "nothing signalled yet");
        assert!(notify(&n));
        assert!(l.wait(1000));
        assert!(!l.wait(20), "auto-reset: one signal wakes one wait");
    }

    #[test]
    fn notifying_without_a_listener_reports_false() {
        assert!(!notify(&name("nobody")));
    }

    #[test]
    fn names_are_validated() {
        assert!(Listener::create("").is_err());
        assert!(Listener::create("a b").is_err());
        assert!(Listener::create(&"x".repeat(65)).is_err());
        assert!(!notify("bad name"));
    }

    #[test]
    fn signals_work_across_threads() {
        let n = name("t");
        let l = Listener::create(&n).unwrap();
        let n2 = n.clone();
        let t = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(100));
            notify(&n2)
        });
        assert!(l.wait(3000));
        assert!(t.join().unwrap());
    }
}
