use crate::model::py::is_format_char;

const NAME_BYTES: usize = 200;

/// Returns a safe attachment file name: the part after the last `/` or `\`, without format characters (category Cf), control characters or any of `/\:*?"<>|`, stripped of surrounding whitespace, leading dots and trailing dots and spaces, prefixed with `_` when it is a Windows device name (con, prn, aux, nul, com<d>, lpt<d>, with or without an extension), cut to 200 UTF-8 bytes keeping an extension of up to 16 characters, and `file` when nothing is left.
pub fn safe_name(name: &str) -> String {
    let base = name.rsplit(['/', '\\']).next().unwrap_or("");
    let cleaned: String = base
        .chars()
        .filter(|c| !is_format_char(*c))
        .filter(|c| !((*c as u32) < 0x20 || *c == '\x7f' || "/\\:*?\"<>|".contains(*c)))
        .collect();
    let mut base = cleaned.trim().trim_start_matches('.').trim_end_matches(['.', ' ']).to_string();
    if is_reserved(&base) {
        base = format!("_{base}");
    }
    if base.len() > NAME_BYTES {
        let (stem, suffix) = match base.rfind('.') {
            Some(i) if i > 0 && base[i + 1..].chars().count() <= 16 => (base[..i].to_string(), base[i..].to_string()),
            _ => (base.clone(), String::new()),
        };
        let room = NAME_BYTES - suffix.len();
        let mut cut = room.min(stem.len());
        while !stem.is_char_boundary(cut) {
            cut -= 1;
        }
        base = format!("{}{}", &stem[..cut], suffix);
    }
    if base.is_empty() {
        "file".into()
    } else {
        base
    }
}

/// Returns whether a name is a Windows device name: con, prn, aux, nul, com<digit> or lpt<digit>, case-insensitive, alone or followed by an extension.
fn is_reserved(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or("").to_ascii_lowercase();
    let b = stem.as_bytes();
    matches!(stem.as_str(), "con" | "prn" | "aux" | "nul")
        || (b.len() == 4 && (stem.starts_with("com") || stem.starts_with("lpt")) && b[3].is_ascii_digit())
}
