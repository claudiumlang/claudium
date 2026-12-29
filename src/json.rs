//! JSON as the language server needs it.
use std::fmt;

#[derive(Clone, Debug, PartialEq)]
pub enum Json {
    Null,
    Bool(bool),
    Num(f64),
    Str(String),
    List(Vec<Json>),
    Obj(Vec<(String, Json)>),
}
use Json::*;

impl From<&str> for Json {
    fn from(s: &str) -> Json {
        Str(s.into())
    }
}
impl From<String> for Json {
    fn from(s: String) -> Json {
        Str(s)
    }
}
impl From<u32> for Json {
    fn from(n: u32) -> Json {
        Num(n as f64)
    }
}
impl From<bool> for Json {
    fn from(b: bool) -> Json {
        Bool(b)
    }
}
impl From<Vec<Json>> for Json {
    fn from(l: Vec<Json>) -> Json {
        List(l)
    }
}
pub fn obj<const N: usize>(f: [(&str, Json); N]) -> Json {
    Obj(f.into_iter().map(|(k, v)| (k.into(), v)).collect())
}
impl Json {
    /// A field, or `Null`.
    pub fn get(&self, key: &str) -> &Json {
        match self {
            Obj(f) => f.iter().find(|f| f.0 == key).map_or(&Null, |f| &f.1),
            _ => &Null,
        }
    }
    pub fn str(&self) -> &str {
        if let Str(s) = self { s } else { "" }
    }
    pub fn num(&self) -> u32 {
        if let Num(n) = self { *n as u32 } else { 0 }
    }
    pub fn list(&self) -> &[Json] {
        if let List(l) = self { l } else { &[] }
    }
    pub fn parse(s: &str) -> Option<Json> {
        let mut p = P { s: s.as_bytes(), i: 0 };
        let v = p.value(0)?;
        p.space();
        (p.i == p.s.len()).then_some(v)
    }
}
struct P<'a> {
    s: &'a [u8],
    i: usize,
}
impl P<'_> {
    fn space(&mut self) {
        while self.s.get(self.i).is_some_and(|c| c.is_ascii_whitespace()) {
            self.i += 1;
        }
    }
    fn eat(&mut self, w: &str) -> Option<()> {
        self.space();
        self.s[self.i..].starts_with(w.as_bytes()).then(|| self.i += w.len())
    }
    fn value(&mut self, depth: u32) -> Option<Json> {
        self.space();
        if depth > 200 {
            return None;
        }
        Some(match *self.s.get(self.i)? {
            b'n' => self.eat("null").map(|_| Null)?,
            b't' => self.eat("true").map(|_| Bool(true))?,
            b'f' => self.eat("false").map(|_| Bool(false))?,
            b'"' => Str(self.string()?),
            b'[' => {
                self.i += 1;
                let mut l = vec![];
                while self.eat("]").is_none() {
                    if !l.is_empty() {
                        self.eat(",")?;
                    }
                    l.push(self.value(depth + 1)?);
                }
                List(l)
            }
            b'{' => {
                self.i += 1;
                let mut f = vec![];
                while self.eat("}").is_none() {
                    if !f.is_empty() {
                        self.eat(",")?;
                    }
                    self.space();
                    let k = self.string()?;
                    self.eat(":")?;
                    f.push((k, self.value(depth + 1)?));
                }
                Obj(f)
            }
            _ => {
                let from = self.i;
                while self.s.get(self.i).is_some_and(|c| c.is_ascii_digit() || matches!(c, b'-' | b'+' | b'.' | b'e' | b'E')) {
                    self.i += 1;
                }
                Num(std::str::from_utf8(&self.s[from..self.i]).ok()?.parse().ok()?)
            }
        })
    }
    fn hex(&mut self) -> Option<u32> {
        let n = u32::from_str_radix(std::str::from_utf8(self.s.get(self.i..self.i + 4)?).ok()?, 16).ok()?;
        self.i += 4;
        Some(n)
    }
    fn string(&mut self) -> Option<String> {
        if self.s.get(self.i) != Some(&b'"') {
            return None;
        }
        self.i += 1;
        let mut o = vec![];
        loop {
            let c = *self.s.get(self.i)?;
            self.i += 1;
            match c {
                b'"' => return String::from_utf8(o).ok(),
                b'\\' => {
                    let e = *self.s.get(self.i)?;
                    self.i += 1;
                    let c = match e {
                        b'n' => '\n',
                        b't' => '\t',
                        b'r' => '\r',
                        b'b' => '\u{8}',
                        b'f' => '\u{c}',
                        b'u' => {
                            let mut n = self.hex()?;
                            // Two halves make one character beyond the first 65536.
                            if (0xD800..0xDC00).contains(&n) && self.s[self.i..].starts_with(b"\\u") {
                                self.i += 2;
                                n = 0x10000 + ((n - 0xD800) << 10) + (self.hex()?.wrapping_sub(0xDC00) & 0x3FF);
                            }
                            char::from_u32(n).unwrap_or('\u{FFFD}')
                        }
                        c => c as char,
                    };
                    o.extend(c.encode_utf8(&mut [0; 4]).bytes());
                }
                c => o.push(c),
            }
        }
    }
}
impl fmt::Display for Json {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let text = |f: &mut fmt::Formatter, s: &str| {
            f.write_str("\"")?;
            for c in s.chars() {
                match c {
                    '"' => f.write_str("\\\"")?,
                    '\\' => f.write_str("\\\\")?,
                    '\n' => f.write_str("\\n")?,
                    c if c < ' ' => write!(f, "\\u{:04x}", c as u32)?,
                    c => write!(f, "{c}")?,
                }
            }
            f.write_str("\"")
        };
        match self {
            Null => f.write_str("null"),
            Bool(b) => write!(f, "{b}"),
            Num(n) => write!(f, "{n}"),
            Str(s) => text(f, s),
            List(l) => {
                f.write_str("[")?;
                for (i, x) in l.iter().enumerate() {
                    write!(f, "{}{x}", if i > 0 { "," } else { "" })?;
                }
                f.write_str("]")
            }
            Obj(o) => {
                f.write_str("{")?;
                for (i, (k, x)) in o.iter().enumerate() {
                    f.write_str(if i > 0 { "," } else { "" })?;
                    text(f, k)?;
                    write!(f, ":{x}")?;
                }
                f.write_str("}")
            }
        }
    }
}
