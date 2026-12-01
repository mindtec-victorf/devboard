use crate::error::{BoardError, Result};
use crate::store::schema;
use rusqlite::{Connection, OpenFlags, Transaction, TransactionBehavior};
use std::path::{Path, PathBuf};

pub struct Db {
    pub conn: Connection,
    pub home: PathBuf,
    pub shared: bool,
}

pub struct WriteCtx<'a> {
    pub tx: Transaction<'a>,
    undo: Vec<(PathBuf, Option<Vec<u8>>)>,
}

/// Converts a SQLite error into `BoardError::Io` with its message.
pub fn sql_err(e: rusqlite::Error) -> BoardError {
    BoardError::Io(e.to_string())
}

/// Returns the data root: `DEVBOARD_HOME` when set and non-empty (with `~` expanded), else `~/.devboard`.
pub fn home() -> PathBuf {
    match std::env::var("DEVBOARD_HOME").ok().filter(|h| !h.is_empty()) {
        Some(h) => crate::model::paths::expand_user(&h),
        None => crate::model::paths::home_dir().unwrap_or_default().join(".devboard"),
    }
}

/// Returns the database path inside a data root: `<home>/devboard.db`.
pub fn db_path(home: &Path) -> PathBuf {
    home.join("devboard.db")
}

/// Applies the connection settings every devboard connection uses: a 5 s busy timeout, foreign keys on, and WAL journaling.
fn configure(conn: &Connection) -> Result<()> {
    conn.busy_timeout(std::time::Duration::from_millis(5000)).map_err(sql_err)?;
    conn.pragma_update(None, "foreign_keys", "ON").map_err(sql_err)?;
    Ok(())
}

impl Db {
    /// Opens the database of `home` for writing, creating the folder, the file and the schema when missing; the journal is WAL, or DELETE with the shared-home lock when the folder is on a shared filesystem (see `lock::detect_shared`) or the database is already in DELETE mode because another machine or system detected one (shared mode is sticky unless DEVBOARD_SHARED forces it).
    pub fn open_rw(home: &Path) -> Result<Db> {
        std::fs::create_dir_all(home)?;
        let conn = Connection::open(db_path(home)).map_err(sql_err)?;
        configure(&conn)?;
        let current: String = conn.query_row("PRAGMA journal_mode", [], |r| r.get(0)).map_err(sql_err)?;
        let version: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0)).map_err(sql_err)?;
        let was_shared = version > 0 && current.eq_ignore_ascii_case("delete");
        let shared = crate::store::lock::shared_env().unwrap_or_else(|| was_shared || crate::store::lock::detect_shared(home));
        let _guard = if shared { Some(crate::store::lock::HomeLock::acquire(home)?) } else { None };
        let mode = if shared { "PRAGMA journal_mode=DELETE" } else { "PRAGMA journal_mode=WAL" };
        conn.query_row(mode, [], |r| r.get::<_, String>(0)).map_err(sql_err)?;
        if version < schema::VERSION {
            conn.execute_batch(schema::SQL).map_err(sql_err)?;
            conn.pragma_update(None, "user_version", schema::VERSION).map_err(sql_err)?;
        }
        Ok(Db { conn, home: home.to_path_buf(), shared })
    }

    /// Returns an empty in-memory database for `home`, used to read a data root that has no database yet (rollout ledgers and an empty board list still work).
    pub fn empty(home: &Path) -> Result<Db> {
        let conn = Connection::open_in_memory().map_err(sql_err)?;
        conn.execute_batch(schema::SQL).map_err(sql_err)?;
        Ok(Db { conn, home: home.to_path_buf(), shared: false })
    }

    /// Opens the database of `home` read-only; returns None when the database file does not exist yet.
    pub fn open_ro(home: &Path) -> Result<Option<Db>> {
        let path = db_path(home);
        if !path.exists() {
            return Ok(None);
        }
        let conn = Connection::open_with_flags(&path, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX)
            .map_err(sql_err)?;
        configure(&conn)?;
        Ok(Some(Db { conn, home: home.to_path_buf(), shared: false }))
    }

    /// Runs `f` inside one `BEGIN IMMEDIATE` transaction (holding the shared-home lock first in shared mode) and commits it; when `f` or the commit fails, the transaction rolls back and every card text written through `WriteCtx::write_md` gets its previous bytes back (or is removed when it did not exist).
    pub fn write<T>(&mut self, f: impl FnOnce(&mut WriteCtx) -> Result<T>) -> Result<T> {
        let _guard = if self.shared { Some(crate::store::lock::HomeLock::acquire(&self.home)?) } else { None };
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate).map_err(sql_err)?;
        let mut ctx = WriteCtx { tx, undo: Vec::new() };
        let out = f(&mut ctx);
        let WriteCtx { tx, undo } = ctx;
        let result = match out {
            Ok(v) => tx.commit().map(|_| v).map_err(sql_err),
            Err(e) => {
                let _ = tx.rollback();
                Err(e)
            }
        };
        if result.is_err() {
            for (path, old) in undo.into_iter().rev() {
                match old {
                    Some(bytes) => {
                        let _ = atomic_write(&path, &bytes);
                    }
                    None => {
                        let _ = std::fs::remove_file(&path);
                    }
                }
            }
        }
        result
    }
}

impl WriteCtx<'_> {
    /// Writes a card text file atomically and remembers its previous bytes so a failed transaction can put them back.
    pub fn write_md(&mut self, path: &Path, text: &str) -> Result<()> {
        let old = std::fs::read(path).ok();
        atomic_write(path, text.as_bytes())?;
        self.undo.push((path.to_path_buf(), old));
        Ok(())
    }
}

/// Writes `bytes` to `path` through a temporary file in the same folder and a rename, creating the folder when missing, so readers never see a half-written file.
pub fn atomic_write(path: &Path, bytes: &[u8]) -> Result<()> {
    let dir = path.parent().unwrap_or(Path::new("."));
    std::fs::create_dir_all(dir)?;
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let tmp = dir.join(format!(".{name}.{}.tmp", std::process::id()));
    std::fs::write(&tmp, bytes)?;
    if let Err(e) = std::fs::rename(&tmp, path) {
        let _ = std::fs::remove_file(&tmp);
        return Err(e.into());
    }
    Ok(())
}
