use thiserror::Error;

/// Every failure the core can report. Messages are safe to show in the UI: they never contain
/// IP addresses, file names or other user data (only static text and numbers).
#[derive(Debug, Error)]
pub enum CoreError {
    #[error("database error: {0}")]
    Db(#[from] rusqlite::Error),
    #[error("invalid argument: {0}")]
    Invalid(&'static str),
    #[error("range too large: at most {max_secs} seconds allowed")]
    RangeTooLarge { max_secs: i64 },
    #[error("database schema is newer than this app (version {found}, supported {supported})")]
    SchemaTooNew { found: i64, supported: i64 },
    #[error("geo file rejected: {0}")]
    Geo(&'static str),
    #[error("i/o error: {0}")]
    Io(String),
}

pub type Result<T> = std::result::Result<T, CoreError>;
