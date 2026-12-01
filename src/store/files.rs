use crate::error::{BoardError, Result};
use crate::model::ids::check_by;
use crate::model::names::safe_name;
use crate::model::paths::{expand_user, resolve_path};
use crate::model::py::py_repr;
use crate::store::board::Board;
use crate::store::db::Db;
use crate::store::read::files_of;
use serde_json::{json, Map, Value};
use sha1::{Digest, Sha1};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

/// Returns the lowercase hex sha1 of a byte slice.
fn hex(digest: &[u8]) -> String {
    digest.iter().map(|b| format!("{b:02x}")).collect()
}

impl Board {
    /// Returns the folder holding a card's copied attachments: `<home>/<board>/files/<card>`.
    pub fn files_dir(&self, cid: &str) -> PathBuf {
        self.dir.join("files").join(cid)
    }

    /// Returns a card's current attachments, each {name, size, sha1, mode, path, ts, by}; fails when the card does not exist.
    pub fn files(&self, conn: &rusqlite::Connection, cid: &str) -> Result<Vec<Map<String, Value>>> {
        self.read_card(conn, cid)?;
        Ok(files_of(&self.events(conn, cid)?))
    }

    /// Returns where an attachment's bytes live: the original path for a linked file, else the copy in the card's files folder; fails with `no attachment <repr> on card <repr>`.
    pub fn file_path(&self, conn: &rusqlite::Connection, cid: &str, name: &str) -> Result<PathBuf> {
        let f = self
            .files(conn, cid)?
            .into_iter()
            .find(|f| f.get("name").and_then(Value::as_str) == Some(name))
            .ok_or_else(|| BoardError::NotFound(format!("no attachment {} on card {}", py_repr(name), py_repr(cid))))?;
        Ok(match f.get("mode").and_then(Value::as_str) {
            Some("link") => PathBuf::from(f.get("path").and_then(Value::as_str).unwrap_or("")),
            _ => self.files_dir(cid).join(name),
        })
    }

    /// Copies exactly `len` bytes from `reader` into the card as an attachment named after `filename` (made safe with `safe_name`, then given a `-2`, `-3`… suffix when the name is already used, ignoring case); a stream that ends early leaves nothing behind and fails with `upload ended early; nothing was attached`. Logs an `attach` event {name, size, sha1, mode: copy} and returns the file record.
    #[allow(clippy::too_many_arguments)]
    pub fn attach_stream(&self, db: &mut Db, cid: &str, filename: &str, reader: &mut dyn Read, len: u64, by: &str, src: Option<&str>) -> Result<Map<String, Value>> {
        let by = check_by(by)?;
        self.read_card(&db.conn, cid)?;
        let dir = self.files_dir(cid);
        std::fs::create_dir_all(&dir)?;
        let tmp = dir.join(format!(".up.{}.{}.tmp", std::process::id(), crate::model::time::now_ts().to_bits()));
        let result = (|| -> Result<(String, u64)> {
            let mut out = std::fs::File::create(&tmp)?;
            let mut h = Sha1::new();
            let mut left = len;
            let mut buf = vec![0u8; 1 << 20];
            while left > 0 {
                let want = left.min(buf.len() as u64) as usize;
                let got = reader.read(&mut buf[..want])?;
                if got == 0 {
                    return Err(BoardError::Usage("upload ended early; nothing was attached".into()));
                }
                out.write_all(&buf[..got])?;
                h.update(&buf[..got]);
                left -= got as u64;
            }
            out.sync_all()?;
            Ok((hex(&h.finalize()), len))
        })();
        let (sha, size) = match result {
            Ok(v) => v,
            Err(e) => {
                let _ = std::fs::remove_file(&tmp);
                return Err(e);
            }
        };
        let name = safe_name(filename);
        let committed = db.write(|ctx| {
            let mut taken: Vec<String> = files_of(&self.events(&ctx.tx, cid)?)
                .iter()
                .filter_map(|f| f.get("name").and_then(Value::as_str).map(str::to_lowercase))
                .collect();
            if let Ok(rd) = std::fs::read_dir(&dir) {
                taken.extend(rd.flatten().map(|e| e.file_name().to_string_lossy().to_lowercase()));
            }
            let (stem, ext) = match name.rfind('.') {
                Some(i) if i > 0 => (name[..i].to_string(), name[i + 1..].to_string()),
                _ => (name.clone(), String::new()),
            };
            let mut fin = name.clone();
            let mut k = 2;
            while taken.contains(&fin.to_lowercase()) {
                fin = if ext.is_empty() { format!("{stem}-{k}") } else { format!("{stem}-{k}.{ext}") };
                k += 1;
            }
            std::fs::rename(&tmp, dir.join(&fin))?;
            self.append_event(
                ctx,
                cid,
                &by,
                "attach",
                None,
                None,
                vec![("name", json!(fin)), ("size", json!(size)), ("sha1", json!(sha)), ("mode", json!("copy"))],
                src,
            )?;
            Ok(fin)
        });
        let fin = match committed {
            Ok(f) => f,
            Err(e) => {
                let _ = std::fs::remove_file(&tmp);
                return Err(e);
            }
        };
        self.files(&db.conn, cid)?
            .into_iter()
            .find(|f| f.get("name").and_then(Value::as_str) == Some(fin.as_str()))
            .ok_or_else(|| BoardError::Io("attachment vanished".into()))
    }

    /// Attaches a local file (with `~` expanded): copied into the board by default, or with `link` referenced in place by its resolved path (sha1 and size computed now; a name already used fails with `card <repr> already has an attachment named <repr>; detach it first`). A path that is not a file fails with `<path> is not a file`.
    pub fn attach(&self, db: &mut Db, cid: &str, path: &str, link: bool, by: &str, src: Option<&str>, cwd: &Path) -> Result<Map<String, Value>> {
        let p = expand_user(path);
        if !p.is_file() {
            return Err(BoardError::Usage(format!("{} is not a file", p.display())));
        }
        let base = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        if !link {
            let len = std::fs::metadata(&p)?.len();
            let mut f = std::fs::File::open(&p)?;
            return self.attach_stream(db, cid, &base, &mut f, len, by, src);
        }
        let by = check_by(by)?;
        let real = resolve_path(&p.to_string_lossy(), cwd);
        let bytes = std::fs::read(&real)?;
        let sha = hex(&Sha1::digest(&bytes));
        let name = safe_name(&base);
        db.write(|ctx| {
            self.read_card(&ctx.tx, cid)?;
            if files_of(&self.events(&ctx.tx, cid)?).iter().any(|f| f.get("name").and_then(Value::as_str) == Some(name.as_str())) {
                return Err(BoardError::Usage(format!(
                    "card {} already has an attachment named {}; detach it first",
                    py_repr(cid),
                    py_repr(&name)
                )));
            }
            self.append_event(
                ctx,
                cid,
                &by,
                "attach",
                None,
                None,
                vec![
                    ("name", json!(name)),
                    ("size", json!(bytes.len())),
                    ("sha1", json!(sha)),
                    ("mode", json!("link")),
                    ("path", json!(real.to_string_lossy())),
                ],
                src,
            )?;
            Ok(())
        })?;
        self.files(&db.conn, cid)?
            .into_iter()
            .find(|f| f.get("name").and_then(Value::as_str) == Some(name.as_str()))
            .ok_or_else(|| BoardError::Io("attachment vanished".into()))
    }

    /// Removes an attachment (deleting the board's copy; a linked file stays where it is) and logs a `detach` event; fails with `no attachment <repr> on card <repr>`.
    pub fn detach(&self, db: &mut Db, cid: &str, name: &str, by: &str, src: Option<&str>) -> Result<Map<String, Value>> {
        let by = check_by(by)?;
        db.write(|ctx| {
            let f = self
                .files(&ctx.tx, cid)?
                .into_iter()
                .find(|f| f.get("name").and_then(Value::as_str) == Some(name))
                .ok_or_else(|| BoardError::NotFound(format!("no attachment {} on card {}", py_repr(name), py_repr(cid))))?;
            if f.get("mode").and_then(Value::as_str) == Some("copy") {
                let _ = std::fs::remove_file(self.files_dir(cid).join(name));
            }
            self.append_event(ctx, cid, &by, "detach", None, None, vec![("name", json!(name))], src)?;
            Ok(())
        })?;
        self.view(&db.conn, cid)
    }
}
