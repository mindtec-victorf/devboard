use std::fmt;

#[derive(Debug)]
pub enum BoardError {
    Usage(String),
    NotFound(String),
    ReadOnly(String),
    Claimed(String),
    Conflict(String, serde_json::Value),
    Io(String),
    Findings,
}

impl BoardError {
    /// Returns the process exit code: 1 for `Findings` (validate/audit problems), 3 for `Claimed` and `Conflict`, 2 for every other error.
    pub fn exit_code(&self) -> i32 {
        match self {
            BoardError::Findings => 1,
            BoardError::Claimed(_) | BoardError::Conflict(..) => 3,
            _ => 2,
        }
    }

    /// Returns the stderr line without its newline: `conflict: <msg>` for `Claimed`/`Conflict`, `error: <msg>` for the others, and an empty string for `Findings`, whose findings were already printed.
    pub fn render(&self) -> String {
        match self {
            BoardError::Findings => String::new(),
            BoardError::Claimed(m) | BoardError::Conflict(m, _) => format!("conflict: {m}"),
            BoardError::Usage(m) | BoardError::NotFound(m) | BoardError::ReadOnly(m) | BoardError::Io(m) => {
                format!("error: {m}")
            }
        }
    }
}

impl fmt::Display for BoardError {
    /// Writes the same text as `render`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.render())
    }
}

impl From<std::io::Error> for BoardError {
    /// Converts an I/O error into `BoardError::Io` carrying the OS message.
    fn from(e: std::io::Error) -> Self {
        BoardError::Io(e.to_string())
    }
}

pub type Result<T> = std::result::Result<T, BoardError>;
