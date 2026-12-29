//! Text to tokens. Strings with `{expr}` parts carry their own token lists.
use crate::ast::*;

#[derive(Clone, Debug, PartialEq)]
pub enum K {
    Ident(Sym),
    Int(u64),
    Char(u8),
    Float(f64),
    Str(Vec<StrPart>),
    Later(Later),
    // keywords
    Fn, Let, Var, Mut, Move, If, Else, While, For, In, Return, Break, Continue,
    Struct, Enum, Match, Import, Extern, Const, Test, As, True, False, Soa,
    // punctuation
    LParen, RParen, LBrace, RBrace, LBracket, RBracket, Comma, Colon, ColonColon,
    Semi, Dot, DotDot, DotDotEq, Arrow, FatArrow, Question, Assign, OpAssign(BinOp),
    Op(BinOp), Bang,
    Eof,
}
#[derive(Clone, Debug, PartialEq)]
pub enum StrPart {
    Lit(Vec<u8>),
    Toks(Vec<Tok>, Spec),
}
#[derive(Clone, Debug, PartialEq)]
pub struct Tok {
    pub k: K,
    pub pos: Pos,
    /// First token on its line. Statements end at line breaks.
    pub nl: bool,
}

struct Lexer<'a> {
    s: &'a [u8],
    i: usize,
    line: u32,
    line_start: usize,
    file: u32,
    depth: u32,
    /// The last token was a `.`, so digits here name a part of a tuple.
    dot: bool,
    /// Jump over the bodies of functions, see `Later`.
    skip: bool,
}
/// Where the body of a library function is, which is read when something uses the
/// function: a program uses few, and reading them all took most of a small compile.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Later {
    from: usize,
    to: usize,
    line: u32,
}
impl Later {
    pub fn lex(self, src: &str, file: u32) -> Res<Vec<Tok>> {
        let start = src[..self.from].rfind('\n').map_or(0, |i| i + 1);
        all(Lexer { s: &src.as_bytes()[..self.to], i: self.from, line: self.line, line_start: start, file, depth: 0, dot: false, skip: false })
    }
}

pub fn lex(src: &str, file: u32, skip: bool) -> Res<Vec<Tok>> {
    all(Lexer { s: src.as_bytes(), i: 0, line: 1, line_start: 0, file, depth: 0, dot: false, skip })
}
fn all(mut lx: Lexer) -> Res<Vec<Tok>> {
    let mut out = Vec::with_capacity((lx.s.len() - lx.i) / if lx.skip { 16 } else { 4 } + 8);
    loop {
        let t = lx.next()?;
        let end = t.k == K::Eof;
        out.push(t);
        if end {
            return Ok(out);
        }
    }
}

/// Every token with the bytes it takes up.
pub fn spans(src: &str, file: u32) -> Res<Vec<(Tok, usize, usize)>> {
    let mut lx = Lexer { s: src.as_bytes(), i: 0, line: 1, line_start: 0, file, depth: 0, dot: false, skip: false };
    let mut out = vec![];
    let mut starts = vec![0];
    starts.extend(src.bytes().enumerate().filter(|b| b.1 == b'\n').map(|b| b.0 + 1));
    loop {
        let t = lx.next()?;
        let from = starts[t.pos.line as usize - 1] + t.pos.col as usize - 1;
        let end = t.k == K::Eof;
        out.push((t, from, lx.i));
        if end {
            return Ok(out);
        }
    }
}

impl Lexer<'_> {
    fn pos(&self) -> Pos {
        Pos { file: self.file, line: self.line, col: (self.i - self.line_start) as u32 + 1 }
    }
    fn at(&self, o: usize) -> u8 {
        *self.s.get(self.i + o).unwrap_or(&0)
    }
    fn next(&mut self) -> Res<Tok> {
        let mut nl = self.i == 0;
        // Some Windows editors mark UTF-8 this way.
        if nl && self.s.starts_with(b"\xEF\xBB\xBF") {
            self.i = 3;
        }
        loop {
            match self.at(0) {
                b'\n' => {
                    self.i += 1;
                    self.line += 1;
                    self.line_start = self.i;
                    nl = true;
                }
                b' ' | b'\t' | b'\r' => self.i += 1,
                b'/' if self.at(1) == b'/' => {
                    while self.i < self.s.len() && self.at(0) != b'\n' {
                        self.i += 1;
                    }
                }
                _ => break,
            }
        }
        let pos = self.pos();
        let tok = |k| Ok(Tok { k, pos, nl });
        if self.i >= self.s.len() {
            return tok(K::Eof);
        }
        let c = self.at(0);
        // The library is formatted: such a body ends at the next line that starts with `}`.
        if self.skip && c == b'{' && self.at(1) == b'\n' && self.s[self.line_start..].starts_with(b"fn ") {
            let (from, line) = (self.i, self.line);
            loop {
                self.i += 1;
                if self.i >= self.s.len() {
                    return err(pos, "this function has no end");
                }
                if self.at(0) == b'\n' {
                    self.line += 1;
                    self.line_start = self.i + 1;
                    if self.at(1) == b'}' {
                        break;
                    }
                }
            }
            self.i += 2;
            return tok(K::Later(Later { from, to: self.i, line }));
        }
        let part = std::mem::take(&mut self.dot);
        if c.is_ascii_alphabetic() || c == b'_' {
            let st = self.i;
            while self.at(0).is_ascii_alphanumeric() || self.at(0) == b'_' {
                self.i += 1;
            }
            let w = std::str::from_utf8(&self.s[st..self.i]).unwrap();
            return tok(match w {
                "fn" => K::Fn,
                "let" => K::Let,
                "var" => K::Var,
                "mut" => K::Mut,
                "move" => K::Move,
                "if" => K::If,
                "else" => K::Else,
                "while" => K::While,
                "for" => K::For,
                "in" => K::In,
                "return" => K::Return,
                "break" => K::Break,
                "continue" => K::Continue,
                "struct" => K::Struct,
                "enum" => K::Enum,
                "match" => K::Match,
                "import" => K::Import,
                "extern" => K::Extern,
                "const" => K::Const,
                "test" => K::Test,
                "as" => K::As,
                "true" => K::True,
                "false" => K::False,
                "soa" => K::Soa,
                _ => K::Ident(sym(w)),
            });
        }
        if c.is_ascii_digit() {
            if part {
                let st = self.i;
                while self.at(0).is_ascii_digit() {
                    self.i += 1;
                }
                return tok(K::Ident(sym(std::str::from_utf8(&self.s[st..self.i]).unwrap())));
            }
            let k = self.number(pos)?;
            return tok(k);
        }
        if c == b'"' {
            let k = self.string(pos)?;
            return tok(k);
        }
        if c == b'\'' {
            self.i += 1;
            let b = match self.at(0) {
                b'\\' => self.escape()?,
                b if b.is_ascii() && b >= b' ' && b != b'\'' => {
                    self.i += 1;
                    b
                }
                _ => return err_help(pos, "a character literal holds one ASCII character", "use a string for other text"),
            };
            if self.at(0) != b'\'' {
                return err(pos, "character literal is missing its closing '");
            }
            self.i += 1;
            return tok(K::Char(b));
        }
        use BinOp::*;
        let (n, k) = match (c, self.at(1), self.at(2)) {
            (b'<', b'<', b'=') => (3, K::OpAssign(Shl)),
            (b'>', b'>', b'=') => (3, K::OpAssign(Shr)),
            (b'-', b'>', _) => (2, K::Arrow),
            (b'=', b'>', _) => (2, K::FatArrow),
            (b'=', b'=', _) => (2, K::Op(Eq)),
            (b'!', b'=', _) => (2, K::Op(Ne)),
            (b'<', b'=', _) => (2, K::Op(Le)),
            (b'>', b'=', _) => (2, K::Op(Ge)),
            (b'<', b'<', _) => (2, K::Op(Shl)),
            (b'>', b'>', _) => (2, K::Op(Shr)),
            (b'&', b'&', _) => (2, K::Op(And)),
            (b'|', b'|', _) => (2, K::Op(Or)),
            (b':', b':', _) => (2, K::ColonColon),
            (b'.', b'.', b'=') => (3, K::DotDotEq),
            (b'.', b'.', _) => (2, K::DotDot),
            (b'+', b'=', _) => (2, K::OpAssign(Add)),
            (b'-', b'=', _) => (2, K::OpAssign(Sub)),
            (b'*', b'=', _) => (2, K::OpAssign(Mul)),
            (b'/', b'=', _) => (2, K::OpAssign(Div)),
            (b'%', b'=', _) => (2, K::OpAssign(Rem)),
            (b'&', b'=', _) => (2, K::OpAssign(BitAnd)),
            (b'|', b'=', _) => (2, K::OpAssign(BitOr)),
            (b'^', b'=', _) => (2, K::OpAssign(BitXor)),
            (b'+', ..) => (1, K::Op(Add)),
            (b'-', ..) => (1, K::Op(Sub)),
            (b'*', ..) => (1, K::Op(Mul)),
            (b'/', ..) => (1, K::Op(Div)),
            (b'%', ..) => (1, K::Op(Rem)),
            (b'&', ..) => (1, K::Op(BitAnd)),
            (b'|', ..) => (1, K::Op(BitOr)),
            (b'^', ..) => (1, K::Op(BitXor)),
            (b'<', ..) => (1, K::Op(Lt)),
            (b'>', ..) => (1, K::Op(Gt)),
            (b'=', ..) => (1, K::Assign),
            (b'!', ..) => (1, K::Bang),
            (b'(', ..) => (1, K::LParen),
            (b')', ..) => (1, K::RParen),
            (b'{', ..) => (1, K::LBrace),
            (b'}', ..) => (1, K::RBrace),
            (b'[', ..) => (1, K::LBracket),
            (b']', ..) => (1, K::RBracket),
            (b',', ..) => (1, K::Comma),
            (b':', ..) => (1, K::Colon),
            (b';', ..) => (1, K::Semi),
            (b'.', ..) => (1, K::Dot),
            (b'?', ..) => (1, K::Question),
            _ => {
                let ch = String::from_utf8_lossy(&self.s[self.i..]).chars().next().unwrap_or('?');
                return err(pos, format!("unexpected character `{ch}`"));
            }
        };
        self.i += n;
        self.dot = k == K::Dot;
        tok(k)
    }

    fn number(&mut self, pos: Pos) -> Res<K> {
        let radix = match (self.at(0), self.at(1)) {
            (b'0', b'x') => 16,
            (b'0', b'b') => 2,
            _ => 10,
        };
        if radix != 10 {
            self.i += 2;
        }
        let st = self.i;
        let mut float = false;
        loop {
            let c = self.at(0);
            if c == b'_' || (if radix == 16 { c.is_ascii_hexdigit() } else { c.is_ascii_digit() }) {
                self.i += 1;
            } else if radix == 10 && c == b'.' && !float && self.at(1).is_ascii_digit() {
                float = true;
                self.i += 1;
            } else if radix == 10 && (c == b'e' || c == b'E')
                && (self.at(1).is_ascii_digit() || (matches!(self.at(1), b'-' | b'+') && self.at(2).is_ascii_digit()))
            {
                float = true;
                self.i += 2;
                while self.at(0).is_ascii_digit() {
                    self.i += 1;
                }
                break;
            } else {
                break;
            }
        }
        if self.at(0).is_ascii_alphabetic() {
            return err_help(pos, "letters directly after a number", "write a type as `5 as u8` or `let x: u8 = 5`");
        }
        let t: String = self.s[st..self.i].iter().filter(|c| **c != b'_').map(|c| *c as char).collect();
        if float {
            let x: f64 = t.parse().unwrap();
            return if x.is_finite() { Ok(K::Float(x)) } else { err_help(pos, "number is too large for f64", "`1.0 / 0.0` is infinity") };
        }
        if radix == 2 && t.contains(|c| c > '1') {
            return err(pos, "a number after 0b has no digits but 0 and 1");
        }
        match u64::from_str_radix(&t, radix) {
            Ok(v) => Ok(K::Int(v)),
            Err(_) => err(pos, if t.is_empty() { "number has no digits" } else { "number is too large for 64 bits" }),
        }
    }

    fn escape(&mut self) -> Res<u8> {
        let pos = self.pos();
        let c = self.at(1);
        self.i += 2;
        Ok(match c {
            b'n' => b'\n',
            b't' => b'\t',
            b'r' => b'\r',
            b'0' => 0,
            b'\\' | b'"' | b'\'' | b'{' | b'}' => c,
            b'x' => {
                let h = self.s.get(self.i..self.i + 2).filter(|h| h.iter().all(|c| c.is_ascii_hexdigit())).and_then(|h| std::str::from_utf8(h).ok()).and_then(|h| u8::from_str_radix(h, 16).ok());
                self.i += 2;
                match h {
                    Some(v) => v,
                    None => return err(pos, "\\x needs two hex digits"),
                }
            }
            _ => return err_help(pos, "unknown escape", "known: \\n \\t \\r \\0 \\\\ \\\" \\' \\{ \\} \\xNN"),
        })
    }

    fn string(&mut self, pos: Pos) -> Res<K> {
        self.depth += 1;
        if self.depth > 16 {
            return err(pos, "strings are nested too deeply");
        }
        self.i += 1;
        let mut parts = vec![];
        let mut lit = vec![];
        // Between """ and """: where each line starts, as (part, byte in it).
        let tall = self.at(0) == b'"' && self.at(1) == b'"';
        let mut lines: Vec<(usize, usize, Pos)> = vec![];
        if tall {
            self.i += 2;
            while matches!(self.at(0), b' ' | b'\t' | b'\r') {
                self.i += 1;
            }
            if self.at(0) != b'\n' {
                return err(self.pos(), "the text starts on the line after the opening \"\"\"");
            }
        }
        loop {
            if self.i >= self.s.len() || (self.at(0) == b'\n' && !tall) {
                let help = if tall { "end it with \"\"\" on a line of its own" } else { "use \\n for a line break, or \"\"\" for text over several lines" };
                return err_help(pos, "string is missing its closing \"", help);
            }
            match self.at(0) {
                b'\n' => {
                    self.i += 1;
                    self.line += 1;
                    self.line_start = self.i;
                    if !lines.is_empty() {
                        lit.push(b'\n');
                    }
                    lines.push((parts.len(), lit.len(), self.pos()));
                }
                b'\r' if tall && self.at(1) == b'\n' => self.i += 1,
                b'"' if tall && (self.at(1), self.at(2)) != (b'"', b'"') => {
                    lit.push(b'"');
                    self.i += 1;
                }
                b'"' if tall => {
                    let end = self.pos();
                    self.i += 3;
                    parts.push(StrPart::Lit(lit));
                    unindent(&mut parts, &lines, end)?;
                    parts.retain(|p| !matches!(p, StrPart::Lit(b) if b.is_empty()));
                    lit = vec![];
                    break;
                }
                b'"' => {
                    self.i += 1;
                    break;
                }
                b'\\' => {
                    let b = self.escape()?;
                    lit.push(b);
                }
                b'{' => {
                    let open = self.pos();
                    self.i += 1;
                    if tall || !lit.is_empty() {
                        parts.push(StrPart::Lit(std::mem::take(&mut lit)));
                    }
                    let mut toks = vec![];
                    let mut depth = 0;
                    let mut spec = Spec::default();
                    loop {
                        let mut t = self.next()?;
                        match t.k {
                            K::Colon if depth == 0 => {
                                spec = self.spec()?;
                                t.k = K::Eof;
                                toks.push(t);
                                break;
                            }
                            K::LBrace | K::LParen | K::LBracket => depth += 1,
                            K::RParen | K::RBracket => depth -= 1,
                            K::RBrace if depth == 0 => {
                                t.k = K::Eof;
                                toks.push(t);
                                break;
                            }
                            K::RBrace => depth -= 1,
                            K::Eof => return err_help(open, "`{` in a string has no matching `}`", "write \\{ for a plain brace"),
                            _ => {}
                        }
                        toks.push(t);
                    }
                    if toks.len() == 1 {
                        return err_help(open, "empty `{}` in a string", "put an expression inside, or write \\{\\}");
                    }
                    parts.push(StrPart::Toks(toks, spec));
                }
                c => {
                    lit.push(c);
                    self.i += 1;
                }
            }
        }
        if !lit.is_empty() || parts.is_empty() {
            parts.push(StrPart::Lit(lit));
        }
        self.depth -= 1;
        Ok(K::Str(parts))
    }

    /// `[< or >][0][width][.places][x or b]}`
    fn spec(&mut self) -> Res<Spec> {
        let pos = self.pos();
        let mut s = Spec::default();
        if let b'<' | b'>' = self.at(0) {
            s.left = Some(self.at(0) == b'<');
            self.i += 1;
        }
        if self.at(0) == b'0' {
            s.zeros = true;
            self.i += 1;
        }
        let st = self.i;
        s.width = self.small();
        if self.at(0) == b'.' && self.at(1).is_ascii_digit() {
            self.i += 1;
            s.places = Some(self.small());
        }
        if let b'x' | b'b' = self.at(0) {
            s.bits = if self.at(0) == b'x' { 4 } else { 1 };
            self.i += 1;
        }
        if s.width > 1000 || s.places.is_some_and(|p| p > 15) {
            return err(pos, "at most 1000 characters and 15 places can be asked for");
        }
        if self.at(0) != b'}' || s == Spec::default() || (s.zeros && st == self.i) {
            return err_help(pos, "unknown number format", "examples: {x:8} {x:<8} {x:05} {x:.2} {x:8.2} {x:x} {x:08b}");
        }
        self.i += 1;
        Ok(s)
    }
    fn small(&mut self) -> u32 {
        let mut n = 0;
        while self.at(0).is_ascii_digit() {
            n = (n * 10 + (self.at(0) - b'0') as u32).min(9999);
            self.i += 1;
        }
        n
    }
}

/// Removes the last line break of a """ text, and from every line what the
/// closing """ is indented by.
fn unindent(parts: &mut [StrPart], lines: &[(usize, usize, Pos)], end: Pos) -> Res<()> {
    let at = |parts: &[StrPart], p: usize, o: usize| match &parts[p] {
        StrPart::Lit(b) => b[o..].to_vec(),
        _ => vec![],
    };
    let (last, from, _) = *lines.last().unwrap();
    let indent = at(parts, last, from);
    if last + 1 != parts.len() || !indent.iter().all(|c| matches!(c, b' ' | b'\t')) {
        return err(end, "the closing \"\"\" must be on a line of its own");
    }
    for (i, &(p, o, pos)) in lines.iter().enumerate().rev() {
        let have = at(parts, p, o);
        let StrPart::Lit(b) = &mut parts[p] else { continue };
        if i + 1 == lines.len() {
            b.truncate(if i == 0 { 0 } else { o - 1 });
        } else if have.starts_with(&indent) {
            b.drain(o..o + indent.len());
        } else {
            // Blank lines may be shorter.
            let blank = have.iter().take_while(|c| matches!(c, b' ' | b'\t')).count();
            if have.get(blank) != Some(&b'\n') {
                return err_help(pos, "this line is indented less than the closing \"\"\"", "every line needs at least the spaces before the closing \"\"\"");
            }
            b.drain(o..o + blank);
        }
    }
    Ok(())
}
