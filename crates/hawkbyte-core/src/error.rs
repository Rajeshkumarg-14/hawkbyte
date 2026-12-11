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

impl CoreError {
    /// The database file itself is damaged (not a database, or malformed). Retrying cannot help:
    /// the file has to be set aside and a new one started.
    pub fn is_corruption(&self) -> bool {
        use rusqlite::ErrorCode::{DatabaseCorrupt, NotADatabase};
        matches!(self, CoreError::Db(rusqlite::Error::SqliteFailure(e, _)) if matches!(e.code, DatabaseCorrupt | NotADatabase))
    }

    /// Likely to succeed if tried again later: busy, locked, disk full, an I/O hiccup. Data that
    /// failed to save for these reasons should be kept and retried, not dropped.
    pub fn is_transient(&self) -> bool {
        use rusqlite::ErrorCode::{
            DatabaseBusy, DatabaseLocked, DiskFull, OutOfMemory, SystemIoFailure,
        };
        matches!(self, CoreError::Db(rusqlite::Error::SqliteFailure(e, _)) if matches!(e.code, DatabaseBusy | DatabaseLocked | DiskFull | SystemIoFailure | OutOfMemory))
    }
}

pub type Result<T> = std::result::Result<T, CoreError>;

#[cfg(test)]
mod tests {
    use super::*;

    fn sqlite(code: i32) -> CoreError {
        CoreError::Db(rusqlite::Error::SqliteFailure(
            rusqlite::ffi::Error::new(code),
            None,
        ))
    }

    #[test]
    fn corruption_is_recognised() {
        assert!(sqlite(11).is_corruption(), "SQLITE_CORRUPT");
        assert!(sqlite(26).is_corruption(), "SQLITE_NOTADB");
        assert!(!sqlite(5).is_corruption());
        assert!(!CoreError::Invalid("x").is_corruption());
    }

    #[test]
    fn transient_failures_are_recognised() {
        for code in [5, 6, 13, 10] {
            assert!(sqlite(code).is_transient(), "code {code}");
        }
        assert!(
            !sqlite(11).is_transient(),
            "a corrupt file will not fix itself"
        );
        assert!(!CoreError::Invalid("x").is_transient());
        assert!(!CoreError::SchemaTooNew {
            found: 9,
            supported: 1
        }
        .is_transient());
    }

    #[test]
    fn a_real_garbage_file_is_reported_as_corruption() {
        let dir = std::env::temp_dir().join(format!("hawkbyte-corrupt-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("bad.db");
        std::fs::write(&path, vec![0xABu8; 8192]).unwrap();
        let err = crate::db::Store::open(&path).err().expect("must fail");
        assert!(err.is_corruption(), "got: {err}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
