use thiserror::Error;

/// Errors from Windows calls. Messages carry names of calls and numeric codes only.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum WinError {
    #[error("{call} failed with Win32 error {code}")]
    Api { call: &'static str, code: u32 },
    #[error("invalid argument: {0}")]
    Invalid(&'static str),
    #[error("another Hawkbyte instance is already running")]
    AlreadyRunning,
    #[error("the user declined the administrator prompt")]
    ElevationDeclined,
}

impl WinError {
    pub(crate) fn api(call: &'static str, code: u32) -> Self {
        Self::Api { call, code }
    }
}
