//! Resolve a process id to its executable path (no admin needed for most user processes).

use windows::core::PWSTR;
use windows::Win32::Foundation::CloseHandle;
use windows::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
};

/// Full image path for `pid`, or `None` if the process is gone or access is denied.
pub fn image_path(pid: u32) -> Option<String> {
    if pid == 0 {
        return None;
    }
    // SAFETY: plain FFI call; the returned handle is closed below on every path.
    let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }.ok()?;
    let mut buf = vec![0u16; 1024];
    let mut len = buf.len() as u32;
    // SAFETY: `buf` is valid for `len` u16 values; `len` is updated to the number written.
    let res = unsafe {
        QueryFullProcessImageNameW(
            handle,
            PROCESS_NAME_WIN32,
            PWSTR(buf.as_mut_ptr()),
            &mut len,
        )
    };
    // SAFETY: `handle` came from OpenProcess above and is closed exactly once.
    let _ = unsafe { CloseHandle(handle) };
    res.ok()?;
    let len = usize::try_from(len).ok()?.min(buf.len());
    Some(String::from_utf16_lossy(&buf[..len]))
}

/// Short display name (file name without directories) for an image path.
pub fn display_name(path: &str) -> String {
    path.rsplit(['\\', '/']).next().unwrap_or(path).to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn own_process_resolves() {
        let p = image_path(std::process::id()).expect("own path");
        assert!(p.to_ascii_lowercase().ends_with(".exe"), "got {p}");
    }

    #[test]
    fn pid_zero_and_missing_are_none() {
        assert_eq!(image_path(0), None);
        assert_eq!(image_path(u32::MAX - 3), None);
    }

    #[test]
    fn display_name_strips_dirs() {
        assert_eq!(display_name(r"C:\Windows\System32\curl.exe"), "curl.exe");
        assert_eq!(display_name("plain.exe"), "plain.exe");
        assert_eq!(display_name(""), "");
    }
}
