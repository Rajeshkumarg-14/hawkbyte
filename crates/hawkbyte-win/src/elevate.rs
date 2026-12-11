//! Start a program with administrator rights through the normal Windows UAC prompt.

use std::path::Path;

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND, WAIT_TIMEOUT};
use windows::Win32::System::Threading::{GetProcessId, WaitForSingleObject};
use windows::Win32::UI::Shell::{ShellExecuteExW, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW};
use windows::Win32::UI::WindowsAndMessaging::SW_HIDE;

use crate::error::WinError;

/// `ERROR_CANCELLED`: the user pressed No on the UAC prompt.
const ERROR_CANCELLED: u32 = 1223;
const MAX_ARGS_CHARS: usize = 512;

/// A started elevated process. Dropping it releases our handle (it does not stop the process).
pub struct Elevated {
    handle: HANDLE,
    pid: u32,
}

// SAFETY: a process HANDLE is a kernel object reference usable from any thread.
unsafe impl Send for Elevated {}

impl Elevated {
    pub fn pid(&self) -> u32 {
        self.pid
    }

    /// True while the process has not exited.
    pub fn is_running(&self) -> bool {
        // SAFETY: valid process handle; a zero timeout only polls.
        unsafe { WaitForSingleObject(self.handle, 0) == WAIT_TIMEOUT }
    }
}

impl Drop for Elevated {
    fn drop(&mut self) {
        // SAFETY: the handle is closed exactly once.
        let _ = unsafe { CloseHandle(self.handle) };
    }
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Launch `exe` elevated (hidden window). `exe` must be an absolute path to an existing `.exe`.
pub fn run_elevated(exe: &Path, args: &str) -> Result<Elevated, WinError> {
    run_elevated_for(exe, args, None)
}

/// Like [`run_elevated`], with the window that asked for elevation as the prompt's owner
/// (a raw window handle). An owned UAC prompt is brought to the front instead of only flashing
/// in the taskbar when the app is not in the foreground.
pub fn run_elevated_for(
    exe: &Path,
    args: &str,
    owner: Option<isize>,
) -> Result<Elevated, WinError> {
    if !exe.is_absolute() || !exe.is_file() {
        return Err(WinError::Invalid(
            "program must be an absolute path to an existing file",
        ));
    }
    let ext_ok = exe
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("exe"));
    if !ext_ok {
        return Err(WinError::Invalid("program must be an .exe"));
    }
    if args.chars().count() > MAX_ARGS_CHARS || args.contains('\0') {
        return Err(WinError::Invalid("arguments are too long or contain NUL"));
    }
    let file = wide(&exe.to_string_lossy());
    let params = wide(args);
    let mut info = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS,
        hwnd: HWND(owner.unwrap_or(0) as *mut core::ffi::c_void),
        lpVerb: w!("runas"),
        lpFile: PCWSTR(file.as_ptr()),
        lpParameters: PCWSTR(params.as_ptr()),
        nShow: SW_HIDE.0,
        ..Default::default()
    };
    // SAFETY: `info` is fully initialised and the string buffers outlive the call.
    if let Err(e) = unsafe { ShellExecuteExW(&mut info) } {
        let code = u32::try_from(e.code().0 & 0xffff).unwrap_or(0);
        return Err(if code == ERROR_CANCELLED {
            WinError::ElevationDeclined
        } else {
            WinError::api("ShellExecuteExW", code)
        });
    }
    if info.hProcess.is_invalid() {
        return Err(WinError::api("ShellExecuteExW", 0));
    }
    // SAFETY: `hProcess` is a valid process handle returned by ShellExecuteExW.
    let pid = unsafe { GetProcessId(info.hProcess) };
    Ok(Elevated {
        handle: info.hProcess,
        pid,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_relative_missing_and_non_exe() {
        assert!(matches!(
            run_elevated(Path::new("notepad.exe"), ""),
            Err(WinError::Invalid(_))
        ));
        assert!(matches!(
            run_elevated(Path::new(r"C:\definitely\missing\x.exe"), ""),
            Err(WinError::Invalid(_))
        ));
        let me = std::env::current_exe().unwrap();
        let txt = me.with_extension("txt");
        assert!(matches!(run_elevated(&txt, ""), Err(WinError::Invalid(_))));
    }

    #[test]
    fn rejects_bad_arguments() {
        let me = std::env::current_exe().unwrap();
        assert!(matches!(
            run_elevated(&me, "a\0b"),
            Err(WinError::Invalid(_))
        ));
        assert!(matches!(
            run_elevated(&me, &"x".repeat(MAX_ARGS_CHARS + 1)),
            Err(WinError::Invalid(_))
        ));
    }
}
