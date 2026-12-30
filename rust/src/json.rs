//! Lightweight, zero-dependency JSON parser and serializer with Python-compatible formatting.

use std::fmt::Write as _;

const MAX_DEPTH: usize = 128;

#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Null,
    Bool(bool),
    Int(i64),
    Float(f64),
    Str(String),
    Array(Vec<Value>),
    Object(Vec<(String, Value)>),
}

impl Value {
    pub fn obj(entries: Vec<(&str, Value)>) -> Self {
        Self::Object(
            entries
                .into_iter()
                .map(|(k, v)| (k.to_owned(), v))
                .collect(),
        )
    }

    pub fn is_object(&self) -> bool {
        matches!(self, Self::Object(_))
    }

    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Self::Bool(b) => Some(*b),
            _ => None,
        }
    }

    pub fn as_i64(&self) -> Option<i64> {
        match self {
            Self::Int(n) => Some(*n),
            _ => None,
        }
    }

    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Self::Int(n) => Some(*n as f64),
            Self::Float(f) => Some(*f),
            _ => None,
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Self::Str(s) => Some(s),
            _ => None,
        }
    }

    pub fn as_array(&self) -> Option<&[Value]> {
        match self {
            Self::Array(a) => Some(a),
            _ => None,
        }
    }

    pub fn as_array_mut(&mut self) -> Option<&mut Vec<Value>> {
        match self {
            Self::Array(a) => Some(a),
            _ => None,
        }
    }

    pub fn as_object(&self) -> Option<&[(String, Value)]> {
        match self {
            Self::Object(o) => Some(o),
            _ => None,
        }
    }

    pub fn as_object_mut(&mut self) -> Option<&mut Vec<(String, Value)>> {
        match self {
            Self::Object(o) => Some(o),
            _ => None,
        }
    }

    pub fn get(&self, key: &str) -> Option<&Value> {
        self.as_object()?
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v)
    }

    pub fn get_mut(&mut self, key: &str) -> Option<&mut Value> {
        self.as_object_mut()?
            .iter_mut()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v)
    }

    pub fn insert(&mut self, key: impl Into<String>, value: Value) {
        let key = key.into();
        if let Some(entries) = self.as_object_mut() {
            if let Some((_, slot)) = entries.iter_mut().find(|(k, _)| k == &key) {
                *slot = value;
            } else {
                entries.push((key, value));
            }
        }
    }

    pub fn remove(&mut self, key: &str) -> Option<Value> {
        let entries = self.as_object_mut()?;
        let pos = entries.iter().position(|(k, _)| k == key)?;
        Some(entries.remove(pos).1)
    }

    pub fn to_compact_string(&self) -> String {
        let mut out = String::new();
        self.fmt_into(&mut out, false, false, 0, false);
        out
    }

    /// Matches Python `json.dumps(obj)` default formatting (`", "` and `": "`, `ensure_ascii=True`).
    pub fn to_python_ascii(&self) -> String {
        let mut out = String::new();
        self.fmt_into(&mut out, false, true, 0, true);
        out
    }

    /// Matches Python `json.dumps(obj, ensure_ascii=False, indent=2)`.
    pub fn to_pretty_string(&self) -> String {
        let mut out = String::new();
        self.fmt_into(&mut out, true, false, 0, false);
        out
    }

    fn fmt_into(
        &self,
        out: &mut String,
        pretty: bool,
        py_space: bool,
        indent: usize,
        escape_ascii: bool,
    ) {
        match self {
            Self::Null => out.push_str("null"),
            Self::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
            Self::Int(n) => {
                let _ = write!(out, "{n}");
            }
            Self::Float(f) => {
                if !f.is_finite() {
                    out.push_str("null");
                } else {
                    let s = format!("{f}");
                    out.push_str(&s);
                    if !s.contains(['.', 'e', 'E']) {
                        out.push_str(".0");
                    }
                }
            }
            Self::Str(s) => write_json_str(out, s, escape_ascii),
            Self::Array(items) => {
                out.push('[');
                if !items.is_empty() {
                    for (i, item) in items.iter().enumerate() {
                        if i > 0 {
                            out.push(',');
                            if !pretty && py_space {
                                out.push(' ');
                            }
                        }
                        if pretty {
                            out.push('\n');
                            for _ in 0..indent + 2 {
                                out.push(' ');
                            }
                        }
                        item.fmt_into(out, pretty, py_space, indent + 2, escape_ascii);
                    }
                    if pretty {
                        out.push('\n');
                        for _ in 0..indent {
                            out.push(' ');
                        }
                    }
                }
                out.push(']');
            }
            Self::Object(entries) => {
                out.push('{');
                if !entries.is_empty() {
                    for (i, (k, v)) in entries.iter().enumerate() {
                        if i > 0 {
                            out.push(',');
                            if !pretty && py_space {
                                out.push(' ');
                            }
                        }
                        if pretty {
                            out.push('\n');
                            for _ in 0..indent + 2 {
                                out.push(' ');
                            }
                        }
                        write_json_str(out, k, escape_ascii);
                        out.push(':');
                        if pretty || py_space {
                            out.push(' ');
                        }
                        v.fmt_into(out, pretty, py_space, indent + 2, escape_ascii);
                    }
                    if pretty {
                        out.push('\n');
                        for _ in 0..indent {
                            out.push(' ');
                        }
                    }
                }
                out.push('}');
            }
        }
    }
}

fn write_json_str(out: &mut String, s: &str, escape_ascii: bool) {
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\x08' => out.push_str("\\b"),
            '\x0c' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c if escape_ascii && !c.is_ascii() => {
                let mut buf = [0u16; 2];
                for unit in c.encode_utf16(&mut buf) {
                    let _ = write!(out, "\\u{unit:04x}");
                }
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

pub fn parse(input: &str) -> Result<Value, String> {
    let mut parser = Parser {
        bytes: input.as_bytes(),
        pos: 0,
        depth: 0,
    };
    let val = parser.parse_value()?;
    parser.skip_ws();
    if parser.pos != parser.bytes.len() {
        return Err("trailing characters in JSON".to_owned());
    }
    Ok(val)
}

struct Parser<'a> {
    bytes: &'a [u8],
    pos: usize,
    depth: usize,
}

impl<'a> Parser<'a> {
    fn skip_ws(&mut self) {
        while let Some(&b) = self.bytes.get(self.pos) {
            if matches!(b, b' ' | b'\t' | b'\r' | b'\n') {
                self.pos += 1;
            } else {
                break;
            }
        }
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn next(&mut self) -> Option<u8> {
        let b = self.peek()?;
        self.pos += 1;
        Some(b)
    }

    fn parse_value(&mut self) -> Result<Value, String> {
        self.skip_ws();
        match self.peek() {
            Some(b'n') => self.expect_lit(b"null").map(|_| Value::Null),
            Some(b't') => self.expect_lit(b"true").map(|_| Value::Bool(true)),
            Some(b'f') => self.expect_lit(b"false").map(|_| Value::Bool(false)),
            Some(b'"') => self.parse_string().map(Value::Str),
            Some(b'[') => self.parse_array(),
            Some(b'{') => self.parse_object(),
            Some(b'-' | b'0'..=b'9') => self.parse_number(),
            _ => Err(format!("unexpected token at byte {}", self.pos)),
        }
    }

    fn expect_lit(&mut self, lit: &[u8]) -> Result<(), String> {
        if self.bytes.get(self.pos..self.pos + lit.len()) == Some(lit) {
            self.pos += lit.len();
            Ok(())
        } else {
            Err("invalid JSON literal".to_owned())
        }
    }

    fn parse_hex4(&mut self) -> Result<u16, String> {
        let slice = self
            .bytes
            .get(self.pos..self.pos + 4)
            .ok_or_else(|| "truncated unicode escape".to_owned())?;
        if !slice.iter().all(|b| b.is_ascii_hexdigit()) {
            return Err("invalid hex escape".to_owned());
        }
        let s = std::str::from_utf8(slice).map_err(|_| "invalid unicode escape".to_owned())?;
        let val = u16::from_str_radix(s, 16).map_err(|_| "invalid hex escape".to_owned())?;
        self.pos += 4;
        Ok(val)
    }

    fn parse_string(&mut self) -> Result<String, String> {
        if self.next() != Some(b'"') {
            return Err("expected string".to_owned());
        }
        let mut out = String::new();
        while let Some(b) = self.next() {
            match b {
                b'"' => return Ok(out),
                b'\\' => match self.next() {
                    Some(b'"') => out.push('"'),
                    Some(b'\\') => out.push('\\'),
                    Some(b'/') => out.push('/'),
                    Some(b'b') => out.push('\x08'),
                    Some(b'f') => out.push('\x0c'),
                    Some(b'n') => out.push('\n'),
                    Some(b'r') => out.push('\r'),
                    Some(b't') => out.push('\t'),
                    Some(b'u') => {
                        let code = self.parse_hex4()?;
                        if (0xD800..=0xDBFF).contains(&code) {
                            if self.bytes.get(self.pos..self.pos + 2) != Some(b"\\u") {
                                return Err("unpaired high surrogate".to_owned());
                            }
                            self.pos += 2;
                            let low = self.parse_hex4()?;
                            if !(0xDC00..=0xDFFF).contains(&low) {
                                return Err("invalid low surrogate".to_owned());
                            }
                            let cp = 0x10000
                                + (((code as u32 - 0xD800) << 10) | (low as u32 - 0xDC00));
                            let ch = char::from_u32(cp)
                                .ok_or_else(|| "invalid unicode scalar".to_owned())?;
                            out.push(ch);
                        } else if (0xDC00..=0xDFFF).contains(&code) {
                            return Err("unpaired low surrogate".to_owned());
                        } else {
                            let ch = char::from_u32(code as u32)
                                .ok_or_else(|| "invalid unicode scalar".to_owned())?;
                            out.push(ch);
                        }
                    }
                    _ => return Err("invalid escape sequence".to_owned()),
                },
                0x00..=0x1f => return Err("unescaped control character".to_owned()),
                _ => {
                    let start = self.pos - 1;
                    while let Some(&c) = self.bytes.get(self.pos) {
                        if c == b'"' || c == b'\\' || c < 0x20 {
                            break;
                        }
                        self.pos += 1;
                    }
                    let chunk = std::str::from_utf8(&self.bytes[start..self.pos])
                        .map_err(|_| "invalid UTF-8 in JSON string".to_owned())?;
                    out.push_str(chunk);
                }
            }
        }
        Err("unterminated string".to_owned())
    }

    fn parse_number(&mut self) -> Result<Value, String> {
        let start = self.pos;
        if self.peek() == Some(b'-') {
            self.pos += 1;
        }
        match self.peek() {
            Some(b'0') => self.pos += 1,
            Some(b'1'..=b'9') => {
                while self.peek().is_some_and(|b| b.is_ascii_digit()) {
                    self.pos += 1;
                }
            }
            _ => return Err("invalid JSON number".to_owned()),
        }
        let mut is_float = false;
        if self.peek() == Some(b'.') {
            is_float = true;
            self.pos += 1;
            if !self.peek().is_some_and(|b| b.is_ascii_digit()) {
                return Err("invalid JSON fraction".to_owned());
            }
            while self.peek().is_some_and(|b| b.is_ascii_digit()) {
                self.pos += 1;
            }
        }
        if matches!(self.peek(), Some(b'e' | b'E')) {
            is_float = true;
            self.pos += 1;
            if matches!(self.peek(), Some(b'+' | b'-')) {
                self.pos += 1;
            }
            if !self.peek().is_some_and(|b| b.is_ascii_digit()) {
                return Err("invalid JSON exponent".to_owned());
            }
            while self.peek().is_some_and(|b| b.is_ascii_digit()) {
                self.pos += 1;
            }
        }
        let raw = std::str::from_utf8(&self.bytes[start..self.pos])
            .map_err(|_| "invalid number".to_owned())?;
        if !is_float
            && let Ok(n) = raw.parse::<i64>()
        {
            return Ok(Value::Int(n));
        }
        let f = raw
            .parse::<f64>()
            .map_err(|_| "invalid float".to_owned())?;
        if !f.is_finite() {
            return Err("non-finite JSON number".to_owned());
        }
        Ok(Value::Float(f))
    }

    fn parse_array(&mut self) -> Result<Value, String> {
        if self.depth >= MAX_DEPTH {
            return Err("JSON nesting depth exceeded".to_owned());
        }
        self.depth += 1;
        self.pos += 1; // '['
        let mut items = Vec::new();
        self.skip_ws();
        if self.peek() == Some(b']') {
            self.pos += 1;
            self.depth -= 1;
            return Ok(Value::Array(items));
        }
        loop {
            items.push(self.parse_value()?);
            self.skip_ws();
            match self.next() {
                Some(b',') => continue,
                Some(b']') => {
                    self.depth -= 1;
                    return Ok(Value::Array(items));
                }
                _ => return Err("expected ',' or ']'".to_owned()),
            }
        }
    }

    fn parse_object(&mut self) -> Result<Value, String> {
        if self.depth >= MAX_DEPTH {
            return Err("JSON nesting depth exceeded".to_owned());
        }
        self.depth += 1;
        self.pos += 1; // '{'
        let mut entries: Vec<(String, Value)> = Vec::new();
        let mut index: Option<std::collections::HashMap<String, usize>> = None;
        self.skip_ws();
        if self.peek() == Some(b'}') {
            self.pos += 1;
            self.depth -= 1;
            return Ok(Value::Object(entries));
        }
        loop {
            self.skip_ws();
            let key = self.parse_string()?;
            self.skip_ws();
            if self.next() != Some(b':') {
                return Err("expected ':'".to_owned());
            }
            let val = self.parse_value()?;
            if entries.len() >= 16 && index.is_none() {
                index = Some(
                    entries
                        .iter()
                        .enumerate()
                        .map(|(i, (k, _))| (k.clone(), i))
                        .collect(),
                );
            }
            if let Some(map) = index.as_mut() {
                if let Some(&idx) = map.get(&key) {
                    entries[idx].1 = val;
                } else {
                    let idx = entries.len();
                    map.insert(key.clone(), idx);
                    entries.push((key, val));
                }
            } else if let Some((_, existing)) = entries.iter_mut().find(|(k, _)| k == &key) {
                *existing = val;
            } else {
                entries.push((key, val));
            }
            self.skip_ws();
            match self.next() {
                Some(b',') => continue,
                Some(b'}') => {
                    self.depth -= 1;
                    return Ok(Value::Object(entries));
                }
                _ => return Err("expected ',' or '}'".to_owned()),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_and_limits() {
        let raw = r#"{"a": 1, "b": 1.5, "c": "Привет\n\"мир\"", "d": [true, false, null]}"#;
        let parsed = parse(raw).unwrap();
        assert_eq!(parsed.get("a").and_then(Value::as_i64), Some(1));
        assert_eq!(parsed.get("b").and_then(Value::as_f64), Some(1.5));
        assert_eq!(
            parsed.get("c").and_then(Value::as_str),
            Some("Привет\n\"мир\"")
        );
        assert_eq!(parse(&parsed.to_pretty_string()).unwrap(), parsed);
        assert!(parse(&"[".repeat(2000)).is_err());
        assert!(parse(r#""\ud800""#).is_err());
        let fp = Value::Array(vec![Value::Array(vec![
            Value::Str("DP-1".into()),
            Value::Str("Example".into()),
            Value::Null,
        ])]);
        assert_eq!(fp.to_python_ascii(), r#"[["DP-1", "Example", null]]"#);
    }
}
