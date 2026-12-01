use serde_json::Value;

/// Returns Python's `repr()` of a string: single quotes unless the text contains a single quote and no double quote, with backslash, the chosen quote, `\t`, `\n`, `\r` escaped, control and other non-printable characters written as `\xNN`, `\uNNNN` or `\UNNNNNNNN`, and every printable character (accented letters included) kept as is.
pub fn py_repr(s: &str) -> String {
    let quote = if s.contains('\'') && !s.contains('"') { '"' } else { '\'' };
    let mut out = String::with_capacity(s.len() + 2);
    out.push(quote);
    for ch in s.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '\t' => out.push_str("\\t"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            c if c == quote => {
                out.push('\\');
                out.push(c);
            }
            c if !is_printable(c) => {
                let n = c as u32;
                if n < 0x100 {
                    out.push_str(&format!("\\x{n:02x}"));
                } else if n < 0x10000 {
                    out.push_str(&format!("\\u{n:04x}"));
                } else {
                    out.push_str(&format!("\\U{n:08x}"));
                }
            }
            c => out.push(c),
        }
    }
    out.push(quote);
    out
}

/// Returns whether Python's `str.isprintable()` holds for one character: false for C0/C1 controls, DEL, format characters (`is_format_char`), line and paragraph separators, and space separators other than the ASCII space.
pub fn is_printable(c: char) -> bool {
    let n = c as u32;
    if n < 0x20 || (0x7f..=0xa0).contains(&n) {
        return false;
    }
    if matches!(n, 0x1680 | 0x2000..=0x200a | 0x2028 | 0x2029 | 0x202f | 0x205f | 0x3000) {
        return false;
    }
    !is_format_char(c) && !(0xd800..=0xdfff).contains(&n) && !(0xe000..=0xf8ff).contains(&n)
}

/// Returns whether a character is in Unicode general category Cf (format characters such as U+200B zero-width space, U+202E right-to-left override and U+FEFF byte order mark).
pub fn is_format_char(c: char) -> bool {
    matches!(c as u32,
        0x00ad | 0x0600..=0x0605 | 0x061c | 0x06dd | 0x070f | 0x0890..=0x0891 | 0x08e2 | 0x180e
        | 0x200b..=0x200f | 0x202a..=0x202e | 0x2060..=0x2064 | 0x2066..=0x206f | 0xfeff
        | 0xfff9..=0xfffb | 0x110bd | 0x110cd | 0x13430..=0x1343f | 0x1bca0..=0x1bca3
        | 0x1d173..=0x1d17a | 0xe0001 | 0xe0020..=0xe007f)
}

/// Returns Python truthiness of a JSON value: null, false, 0, "", [] and {} are false; everything else is true.
pub fn truthy(v: Option<&Value>) -> bool {
    match v {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => n.as_f64().is_some_and(|f| f != 0.0),
        Some(Value::String(s)) => !s.is_empty(),
        Some(Value::Array(a)) => !a.is_empty(),
        Some(Value::Object(o)) => !o.is_empty(),
    }
}

/// Returns Python's `repr()` of a JSON value: strings quoted like `py_repr`, `True`/`False`/`None`, integers as digits, floats like Python, lists as `[a, b]` and objects as `{'k': v}`.
pub fn py_value_repr(v: &Value) -> String {
    match v {
        Value::String(s) => py_repr(s),
        Value::Bool(b) => if *b { "True".into() } else { "False".into() },
        Value::Null => "None".into(),
        Value::Number(n) if n.is_f64() => crate::model::pyjson::py_float(n.as_f64().unwrap_or(0.0)),
        Value::Number(n) => n.to_string(),
        Value::Array(a) => format!("[{}]", a.iter().map(py_value_repr).collect::<Vec<_>>().join(", ")),
        Value::Object(o) => format!("{{{}}}", o.iter().map(|(k, v)| format!("{}: {}", py_repr(k), py_value_repr(v))).collect::<Vec<_>>().join(", ")),
    }
}
