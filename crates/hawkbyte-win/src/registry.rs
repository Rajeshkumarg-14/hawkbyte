//! "Start with Windows" via the per-user Run key (no administrator rights needed), plus the
//! state Windows' own Startup-apps page keeps, so the toggle never claims something the user
//! switched off in Settings or Task Manager.

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS};
use windows::Win32::System::Registry::{
    RegCloseKey, RegCreateKeyExW, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW,
    HKEY, HKEY_CURRENT_USER, KEY_READ, KEY_SET_VALUE, REG_OPTION_NON_VOLATILE, REG_SZ,
};

use crate::error::WinError;

const RUN_KEY: PCWSTR = w!(r"Software\Microsoft\Windows\CurrentVersion\Run");
const APPROVED_KEY: PCWSTR =
    w!(r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run");
const MAX_COMMAND_CHARS: usize = 1024;

fn valid_name(name: &str) -> Result<(), WinError> {
    let ok = !name.is_empty()
        && name.len() <= 64
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-'));
    if ok {
        Ok(())
    } else {
        Err(WinError::Invalid(
            "autostart name must be 1-64 letters, digits, '_', '.' or '-'",
        ))
    }
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Closes the registry key on drop.
struct Key(HKEY);

impl Drop for Key {
    fn drop(&mut self) {
        // SAFETY: the handle was opened by us and is closed exactly once here.
        let _ = unsafe { RegCloseKey(self.0) };
    }
}

fn open(
    path: PCWSTR,
    access: windows::Win32::System::Registry::REG_SAM_FLAGS,
) -> Result<Option<Key>, WinError> {
    let mut h = HKEY::default();
    // SAFETY: `path` is a NUL-terminated constant and `h` is a valid out pointer.
    let r = unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, path, None, access, &mut h) };
    if r == ERROR_SUCCESS {
        Ok(Some(Key(h)))
    } else if r == ERROR_FILE_NOT_FOUND {
        Ok(None)
    } else {
        Err(WinError::api("RegOpenKeyExW", r.0))
    }
}

/// Register `command` (a full command line, already quoted) to run at sign-in.
pub fn set_autostart(name: &str, command: &str) -> Result<(), WinError> {
    valid_name(name)?;
    if command.is_empty() || command.chars().count() > MAX_COMMAND_CHARS || command.contains('\0') {
        return Err(WinError::Invalid(
            "autostart command is empty, too long or contains NUL",
        ));
    }
    let mut h = HKEY::default();
    // SAFETY: constants and a valid out pointer; the key is created if it does not exist.
    let r = unsafe {
        RegCreateKeyExW(
            HKEY_CURRENT_USER,
            RUN_KEY,
            None,
            PCWSTR::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_SET_VALUE,
            None,
            &mut h,
            None,
        )
    };
    if r != ERROR_SUCCESS {
        return Err(WinError::api("RegCreateKeyExW", r.0));
    }
    let key = Key(h);
    let value = wide(command);
    let bytes: Vec<u8> = value.iter().flat_map(|u| u.to_le_bytes()).collect();
    let name_w = wide(name);
    // SAFETY: `name_w` is NUL-terminated; `bytes` holds the UTF-16 string including its NUL.
    let r = unsafe { RegSetValueExW(key.0, PCWSTR(name_w.as_ptr()), None, REG_SZ, Some(&bytes)) };
    if r == ERROR_SUCCESS {
        Ok(())
    } else {
        Err(WinError::api("RegSetValueExW", r.0))
    }
}

/// Remove the autostart entry. Succeeds if it was not there.
pub fn remove_autostart(name: &str) -> Result<(), WinError> {
    valid_name(name)?;
    let Some(key) = open(RUN_KEY, KEY_SET_VALUE)? else {
        return Ok(());
    };
    let name_w = wide(name);
    // SAFETY: `name_w` is NUL-terminated and the key is open for SET_VALUE.
    let r = unsafe { RegDeleteValueW(key.0, PCWSTR(name_w.as_ptr())) };
    if r == ERROR_SUCCESS || r == ERROR_FILE_NOT_FOUND {
        Ok(())
    } else {
        Err(WinError::api("RegDeleteValueW", r.0))
    }
}

/// Raw bytes of a value, or `None` if the key or value does not exist.
fn query_raw(path: PCWSTR, name: &str) -> Result<Option<Vec<u8>>, WinError> {
    let Some(key) = open(path, KEY_READ)? else {
        return Ok(None);
    };
    let name_w = wide(name);
    let mut size: u32 = 0;
    // SAFETY: first call only asks for the required size.
    let r = unsafe {
        RegQueryValueExW(
            key.0,
            PCWSTR(name_w.as_ptr()),
            None,
            None,
            None,
            Some(&mut size),
        )
    };
    if r == ERROR_FILE_NOT_FOUND {
        return Ok(None);
    }
    if r != ERROR_SUCCESS {
        return Err(WinError::api("RegQueryValueExW", r.0));
    }
    if size as usize > 64 * 1024 {
        return Err(WinError::Invalid("registry value is unexpectedly large"));
    }
    let mut buf = vec![0u8; size as usize];
    // SAFETY: `buf` has `size` writable bytes, matching the size passed in.
    let r = unsafe {
        RegQueryValueExW(
            key.0,
            PCWSTR(name_w.as_ptr()),
            None,
            None,
            Some(buf.as_mut_ptr()),
            Some(&mut size),
        )
    };
    if r != ERROR_SUCCESS {
        return Err(WinError::api("RegQueryValueExW", r.0));
    }
    buf.truncate(size as usize);
    Ok(Some(buf))
}

/// The registered command line, if any.
pub fn autostart_command(name: &str) -> Result<Option<String>, WinError> {
    valid_name(name)?;
    let Some(raw) = query_raw(RUN_KEY, name)? else {
        return Ok(None);
    };
    let units: Vec<u16> = raw
        .as_chunks::<2>()
        .0
        .iter()
        .map(|c| u16::from_le_bytes(*c))
        .collect();
    let end = units.iter().position(|u| *u == 0).unwrap_or(units.len());
    Ok(Some(String::from_utf16_lossy(&units[..end])))
}

/// Windows' Startup-apps page stores a flag per entry. Missing = enabled; an odd first byte
/// (for example `03`) means the user turned it off there.
pub fn approved_by_user(name: &str) -> Result<bool, WinError> {
    valid_name(name)?;
    match query_raw(APPROVED_KEY, name)? {
        Some(v) => Ok(v.first().is_none_or(|b| b & 1 == 0)),
        None => Ok(true),
    }
}

/// True only if the entry exists and Windows would actually run it.
pub fn autostart_effective(name: &str) -> Result<bool, WinError> {
    Ok(autostart_command(name)?.is_some() && approved_by_user(name)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Unique per run so parallel tests never touch each other or a real entry.
    fn test_name(tag: &str) -> String {
        format!("HawkbyteTest-{tag}-{}", std::process::id())
    }

    #[test]
    fn rejects_bad_names_and_commands() {
        assert!(set_autostart("", "x").is_err());
        assert!(set_autostart("bad name", "x").is_err());
        assert!(set_autostart("a\\b", "x").is_err());
        assert!(set_autostart(&"n".repeat(65), "x").is_err());
        assert!(set_autostart("ok", "").is_err());
        assert!(set_autostart("ok", "a\0b").is_err());
        assert!(set_autostart("ok", &"c".repeat(MAX_COMMAND_CHARS + 1)).is_err());
        assert!(remove_autostart("x y").is_err());
        assert!(autostart_command("../x").is_err());
    }

    #[test]
    fn set_read_remove_roundtrip() {
        let n = test_name("rt");
        let cmd = r#""C:\Program Files\Hawkbyte\hawkbyte.exe" --startup"#;
        set_autostart(&n, cmd).unwrap();
        assert_eq!(autostart_command(&n).unwrap().as_deref(), Some(cmd));
        assert!(
            autostart_effective(&n).unwrap(),
            "no StartupApproved entry means enabled"
        );
        remove_autostart(&n).unwrap();
        assert_eq!(autostart_command(&n).unwrap(), None);
        assert!(!autostart_effective(&n).unwrap());
    }

    #[test]
    fn set_twice_overwrites() {
        let n = test_name("ow");
        set_autostart(&n, "first.exe").unwrap();
        set_autostart(&n, "second.exe --startup").unwrap();
        assert_eq!(
            autostart_command(&n).unwrap().as_deref(),
            Some("second.exe --startup")
        );
        remove_autostart(&n).unwrap();
    }

    #[test]
    fn removing_a_missing_entry_is_ok() {
        let n = test_name("missing");
        assert!(remove_autostart(&n).is_ok());
        assert_eq!(autostart_command(&n).unwrap(), None);
    }

    #[test]
    fn unicode_paths_survive() {
        let n = test_name("uni");
        let cmd = "\"C:\\Users\\Zoë\\アプリ\\hawkbyte.exe\" --startup";
        set_autostart(&n, cmd).unwrap();
        assert_eq!(autostart_command(&n).unwrap().as_deref(), Some(cmd));
        remove_autostart(&n).unwrap();
    }
}
