//! Opening the history database at startup, recovering if the file is damaged.
//!
//! A damaged file is never deleted: it is renamed beside the database so the user (or a
//! developer) can still try to rescue it, and a fresh database is started. Problems that are not
//! damage (a database written by a newer version, no permission, a full disk) are reported as they
//! are, because moving the file aside would not fix them.

use std::path::{Path, PathBuf};

use hawkbyte_core::db::Store;

pub struct Opened {
    pub store: Store,
    /// Something the user should be told, for example that a damaged file was replaced.
    pub notice: Option<String>,
}

/// File name with `suffix` appended: `hawkbyte.db` + `-wal` -> `hawkbyte.db-wal`.
fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut s = path.as_os_str().to_owned();
    s.push(suffix);
    PathBuf::from(s)
}

pub fn open_or_recover(path: &Path, now_ts: i64) -> Result<Opened, String> {
    match Store::open(path) {
        Ok(store) => Ok(Opened {
            store,
            notice: None,
        }),
        Err(e) if e.is_corruption() => {
            let aside = with_suffix(path, &format!(".damaged-{now_ts}"));
            std::fs::rename(path, &aside).map_err(|io| {
                format!(
                    "The history database is damaged and could not be moved aside ({}).",
                    io.kind()
                )
            })?;
            // Leftover journal files belong to the damaged database; a new one must not inherit them.
            for ext in ["-wal", "-shm"] {
                let side = with_suffix(path, ext);
                if side.exists() {
                    let _ = std::fs::rename(&side, with_suffix(&aside, ext));
                }
            }
            let store = Store::open(path)
                .map_err(|e2| format!("Could not start a new history database: {e2}"))?;
            let kept = aside
                .file_name()
                .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
            Ok(Opened {
                store,
                notice: Some(format!(
                    "Your usage history file was damaged, so Hawkbyte started a new one. The old file was kept as {kept}."
                )),
            })
        }
        Err(e) => Err(format!("Could not open the history database: {e}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(tag: &str) -> PathBuf {
        let d =
            std::env::temp_dir().join(format!("hawkbyte-recovery-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn a_healthy_database_opens_without_a_notice() {
        let d = dir("ok");
        let o = open_or_recover(&d.join("h.db"), 1).unwrap();
        assert!(o.notice.is_none());
        drop(o);
        // opening it again keeps working (it is not treated as new each time)
        assert!(open_or_recover(&d.join("h.db"), 2)
            .unwrap()
            .notice
            .is_none());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_damaged_database_is_set_aside_not_deleted_and_a_new_one_starts() {
        let d = dir("bad");
        let db = d.join("h.db");
        let garbage = vec![0xABu8; 8192];
        std::fs::write(&db, &garbage).unwrap();
        let o = open_or_recover(&db, 12345).unwrap();
        let notice = o.notice.clone().expect("the user is told");
        assert!(
            notice.contains("damaged") && notice.contains("h.db.damaged-12345"),
            "{notice}"
        );
        let kept = d.join("h.db.damaged-12345");
        assert_eq!(
            std::fs::read(&kept).unwrap(),
            garbage,
            "the damaged file is preserved byte for byte"
        );
        // the new database is usable and empty
        let r = hawkbyte_core::model::Range::new(0, 3600).unwrap();
        assert!(o.store.usage_by_app(r, 5).unwrap().is_empty());
        drop(o);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn leftover_journal_files_go_with_the_damaged_database() {
        let d = dir("wal");
        let db = d.join("h.db");
        std::fs::write(&db, vec![0x11u8; 4096]).unwrap();
        std::fs::write(d.join("h.db-wal"), b"stale wal").unwrap();
        std::fs::write(d.join("h.db-shm"), b"stale shm").unwrap();
        let o = open_or_recover(&db, 7).unwrap();
        assert!(o.notice.is_some());
        // SQLite may itself discard an unusable log while failing to open the damaged file, so
        // the stale log was either moved aside or already gone. What matters is that the new
        // database did not inherit it.
        let reused_wal = std::fs::read(d.join("h.db-wal")).is_ok_and(|b| b == b"stale wal");
        let reused_shm = std::fs::read(d.join("h.db-shm")).is_ok_and(|b| b == b"stale shm");
        assert!(
            !reused_wal && !reused_shm,
            "the new database must not reuse stale journal files"
        );
        drop(o);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_database_from_a_newer_version_is_reported_not_moved() {
        let d = dir("new");
        let db = d.join("h.db");
        {
            let conn = rusqlite_free_create(&db);
            drop(conn);
        }
        let err = open_or_recover(&db, 9).err().expect("must refuse");
        assert!(err.contains("newer"), "{err}");
        assert!(db.exists(), "the file must stay where it is");
        assert!(!d.join("h.db.damaged-9").exists());
        let _ = std::fs::remove_dir_all(&d);
    }

    /// Make a valid SQLite file whose user_version is higher than this app supports, using the
    /// store itself (no direct SQLite dependency in this crate).
    fn rusqlite_free_create(path: &Path) -> Store {
        let s = Store::open(path).unwrap();
        s.connection()
            .execute_batch("PRAGMA user_version=99;")
            .unwrap();
        s
    }

    #[test]
    fn a_missing_folder_is_reported_clearly() {
        let d = dir("nofolder");
        let err = open_or_recover(&d.join("nope").join("h.db"), 3)
            .err()
            .expect("must fail");
        assert!(err.starts_with("Could not open"), "{err}");
        let _ = std::fs::remove_dir_all(&d);
    }
}
