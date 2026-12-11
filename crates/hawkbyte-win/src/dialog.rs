//! A native error box for failures that happen before there is any window to show them in.
//! Hawkbyte has no console in release builds, so without this a startup problem is invisible.

use windows::core::PCWSTR;
use windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR, MB_OK, MB_SETFOREGROUND};

const MAX_CHARS: usize = 900;

/// Text safe for a message box: no NULs or control characters (except newlines), bounded length.
pub fn sanitize(text: &str) -> String {
    let clean: String = text
        .chars()
        .filter(|c| *c == '\n' || !c.is_control())
        .collect();
    if clean.chars().count() > MAX_CHARS {
        let cut: String = clean.chars().take(MAX_CHARS - 1).collect();
        format!("{cut}…")
    } else {
        clean
    }
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Show a modal error box and wait for it to be dismissed.
pub fn show_error(title: &str, text: &str) {
    let t = wide(&sanitize(title));
    let m = wide(&sanitize(text));
    // SAFETY: both strings are NUL-terminated UTF-16 buffers that outlive the call; no owner window.
    let _ = unsafe {
        MessageBoxW(
            None,
            PCWSTR(m.as_ptr()),
            PCWSTR(t.as_ptr()),
            MB_OK | MB_ICONERROR | MB_SETFOREGROUND,
        )
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn control_characters_are_removed_but_newlines_kept() {
        assert_eq!(sanitize("a\0b\x07c\nd"), "abc\nd");
        assert_eq!(sanitize("tab\there"), "tabhere");
    }

    #[test]
    fn long_text_is_cut_with_an_ellipsis() {
        let s = sanitize(&"x".repeat(5000));
        assert_eq!(s.chars().count(), MAX_CHARS);
        assert!(s.ends_with('…'));
        assert_eq!(sanitize("short"), "short");
    }

    #[test]
    fn unicode_is_not_split() {
        let s = sanitize(&"é".repeat(2000));
        assert!(s.chars().all(|c| c == 'é' || c == '…'));
    }
}
