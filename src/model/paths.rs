use std::path::{Component, Path, PathBuf};

/// Returns `p` with a leading `~` or `~/` replaced by the user's home directory (`HOME`, or `USERPROFILE` on Windows); other paths are returned unchanged.
pub fn expand_user(p: &str) -> PathBuf {
    if p == "~" || p.starts_with("~/") || p.starts_with("~\\") {
        if let Some(h) = home_dir() {
            return if p.len() == 1 { h } else { h.join(&p[2..]) };
        }
    }
    PathBuf::from(p)
}

/// Returns the user's home directory from `HOME`, else `USERPROFILE`, else None.
pub fn home_dir() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .filter(|h| !h.is_empty())
        .or_else(|| std::env::var_os("USERPROFILE").filter(|h| !h.is_empty()))
        .map(PathBuf::from)
}

/// Returns the absolute form of `p` like Python's non-strict `Path(p).expanduser().resolve()`: `~` is expanded, a relative path is joined to `cwd`, the longest existing prefix is canonicalised (symlinks resolved) and the remaining components are appended with `.` dropped and `..` removing the previous component.
pub fn resolve_path(p: &str, cwd: &Path) -> PathBuf {
    let expanded = expand_user(p);
    let abs = if expanded.is_absolute() { expanded } else { cwd.join(expanded) };
    let mut lexical = PathBuf::new();
    for c in abs.components() {
        match c {
            Component::CurDir => {}
            Component::ParentDir => {
                lexical.pop();
            }
            other => lexical.push(other.as_os_str()),
        }
    }
    let mut existing = lexical.clone();
    let mut rest: Vec<std::ffi::OsString> = Vec::new();
    loop {
        if let Ok(real) = std::fs::canonicalize(&existing) {
            let mut out = strip_verbatim(real);
            for part in rest.iter().rev() {
                out.push(part);
            }
            return out;
        }
        match existing.file_name() {
            Some(name) => {
                rest.push(name.to_os_string());
                existing.pop();
            }
            None => return lexical,
        }
    }
}

/// Returns `p` without the Windows `\\?\` verbatim prefix that `canonicalize` adds; other paths are returned unchanged.
pub fn strip_verbatim(p: PathBuf) -> PathBuf {
    let s = p.to_string_lossy();
    if let Some(rest) = s.strip_prefix(r"\\?\") {
        if !rest.starts_with("UNC\\") {
            return PathBuf::from(rest);
        }
    }
    p
}

/// Returns whether `child` equals `parent` or lies inside it, comparing whole path components (case-insensitively on Windows), so `/x/proj` does not contain `/x/project`.
pub fn is_within(child: &Path, parent: &Path) -> bool {
    let norm = |p: &Path| -> Vec<String> {
        p.components()
            .map(|c| {
                let s = c.as_os_str().to_string_lossy().into_owned();
                if cfg!(windows) { s.to_lowercase() } else { s }
            })
            .collect()
    };
    let (c, p) = (norm(child), norm(parent));
    c.len() >= p.len() && c[..p.len()] == p[..]
}
