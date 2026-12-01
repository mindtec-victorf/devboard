use serde_json::{Number, Value};

/// Serialises a JSON value exactly like Python's `json.dumps`: with `indent` = None it is one line with `", "` and `": "` separators; with `indent` = Some(n) every item sits on its own line indented by n spaces per level, with `","` at line ends and `": "` after keys, and empty lists and objects written as `[]` and `{}`. With `ensure_ascii` every non-ASCII character is written as `\uXXXX` (surrogate pairs above U+FFFF). Floats use Python's repr (`2.0`, `1e+16`, `1e-07`).
pub fn dumps(v: &Value, indent: Option<usize>, ensure_ascii: bool) -> String {
    let mut out = String::new();
    write_value(&mut out, v, indent, 0, ensure_ascii);
    out
}

/// Appends one value at nesting `level` to `out` (see `dumps`).
fn write_value(out: &mut String, v: &Value, indent: Option<usize>, level: usize, ascii: bool) {
    match v {
        Value::Null => out.push_str("null"),
        Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Value::Number(n) => out.push_str(&number(n)),
        Value::String(s) => write_str(out, s, ascii),
        Value::Array(a) => {
            if a.is_empty() {
                out.push_str("[]");
                return;
            }
            out.push('[');
            for (i, item) in a.iter().enumerate() {
                sep(out, i, indent, level + 1);
                write_value(out, item, indent, level + 1, ascii);
            }
            close(out, indent, level);
            out.push(']');
        }
        Value::Object(o) => {
            if o.is_empty() {
                out.push_str("{}");
                return;
            }
            out.push('{');
            for (i, (k, item)) in o.iter().enumerate() {
                sep(out, i, indent, level + 1);
                write_str(out, k, ascii);
                out.push_str(": ");
                write_value(out, item, indent, level + 1, ascii);
            }
            close(out, indent, level);
            out.push('}');
        }
    }
}

/// Writes the separator before item `i`: nothing or `, ` on one line; a newline and indentation (after `,` from the second item) when indenting.
fn sep(out: &mut String, i: usize, indent: Option<usize>, level: usize) {
    match indent {
        None => {
            if i > 0 {
                out.push_str(", ");
            }
        }
        Some(n) => {
            if i > 0 {
                out.push(',');
            }
            out.push('\n');
            out.push_str(&" ".repeat(n * level));
        }
    }
}

/// Writes the newline and indentation before a closing bracket when indenting.
fn close(out: &mut String, indent: Option<usize>, level: usize) {
    if let Some(n) = indent {
        out.push('\n');
        out.push_str(&" ".repeat(n * level));
    }
}

/// Writes a JSON string literal with Python's escapes: `\"`, `\\`, `\n`, `\r`, `\t`, `\b`, `\f`, other characters below U+0020 as `\u00XX`, and with `ascii` every non-ASCII character as lowercase `\uXXXX`.
fn write_str(out: &mut String, s: &str, ascii: bool) {
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c if ascii && (c as u32) > 0x7e => {
                let mut buf = [0u16; 2];
                for unit in c.encode_utf16(&mut buf) {
                    out.push_str(&format!("\\u{unit:04x}"));
                }
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

/// Returns a JSON number as Python writes it: integers as digits, floats with `py_float`.
fn number(n: &Number) -> String {
    match n.as_f64() {
        Some(f) if n.is_f64() => py_float(f),
        _ => n.to_string(),
    }
}

/// Returns Python's `repr()` of a float: the shortest round-trip digits, in positional form with at least one decimal (`2.0`, `0.0001`) when the decimal exponent is between -4 and 15, else in scientific form with a signed two-digit-minimum exponent (`1e+16`, `1.5e-07`); NaN and infinities as `NaN`, `Infinity`, `-Infinity`.
pub fn py_float(f: f64) -> String {
    if f.is_nan() {
        return "NaN".into();
    }
    if f.is_infinite() {
        return if f > 0.0 { "Infinity".into() } else { "-Infinity".into() };
    }
    let e = format!("{f:e}");
    let (mant, exp) = e.split_once('e').expect("exp");
    let exp: i32 = exp.parse().expect("int");
    let neg = mant.starts_with('-');
    let digits: String = mant.chars().filter(|c| c.is_ascii_digit()).collect();
    let sign = if neg { "-" } else { "" };
    if (-4..16).contains(&exp) {
        let point = exp + 1;
        let s = if point <= 0 {
            format!("0.{}{}", "0".repeat((-point) as usize), digits)
        } else if point as usize >= digits.len() {
            format!("{}{}.0", digits, "0".repeat(point as usize - digits.len()))
        } else {
            format!("{}.{}", &digits[..point as usize], &digits[point as usize..])
        };
        format!("{sign}{s}")
    } else {
        let m = if digits.len() > 1 { format!("{}.{}", &digits[..1], &digits[1..]) } else { digits };
        format!("{sign}{m}e{}{:02}", if exp < 0 { '-' } else { '+' }, exp.abs())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn floats_like_python() {
        assert_eq!(py_float(2.0), "2.0");
        assert_eq!(py_float(1e16), "1e+16");
        assert_eq!(py_float(1e15), "1000000000000000.0");
        assert_eq!(py_float(0.0001), "0.0001");
        assert_eq!(py_float(1e-7), "1e-07");
        assert_eq!(py_float(-2.5), "-2.5");
        assert_eq!(py_float(0.1), "0.1");
        assert_eq!(py_float(123.456), "123.456");
    }

    #[test]
    fn dumps_like_python() {
        let v = json!({"a": [1, 2.0, null], "b": {}, "c": [], "ç": "x\u{1}\"y"});
        assert_eq!(dumps(&v, None, false), r#"{"a": [1, 2.0, null], "b": {}, "c": [], "ç": "x\u0001\"y"}"#);
        assert_eq!(dumps(&v, Some(2), false), "{\n  \"a\": [\n    1,\n    2.0,\n    null\n  ],\n  \"b\": {},\n  \"c\": [],\n  \"ç\": \"x\\u0001\\\"y\"\n}");
        let exp = format!("\"a{0}00e7{0}00e3o {0}00b7 {0}2713 {0}d83d{0}de00\"", "\\u");
        assert_eq!(dumps(&json!("a\u{e7}\u{e3}o \u{b7} \u{2713} \u{1f600}"), None, true), exp);
    }
}
