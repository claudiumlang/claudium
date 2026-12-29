//! `claudium lsp`: the language server that editors start and talk to through
//! its input and output. Protocol: https://microsoft.github.io/language-server-protocol
use crate::ast::{Error, Pos};
use crate::json::{obj, Json};
use crate::lex::{self, K};
use crate::{doc, fmt, Loaded, Opts, STD};
use std::collections::{BTreeSet, HashMap};
use std::io::{BufRead, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc;

/// What the compiler found out about a name in the source.
#[derive(Clone, Debug)]
pub struct Note {
    pub pos: Pos,
    pub name: String,
    /// `x: i64` for a variable or field, empty for anything declared elsewhere.
    pub text: String,
    /// Where the declaration begins.
    pub def: Option<Pos>,
}
#[derive(Default)]
pub struct Notes {
    pub list: Vec<Note>,
    /// For the types of variables: their fields.
    pub fields: HashMap<String, Vec<(String, String)>>,
}

#[derive(Default)]
struct Server {
    open: HashMap<PathBuf, String>,
    /// For every open file, the result of the last check that got through.
    known: HashMap<PathBuf, (Loaded, Notes)>,
    /// Files with problems on display, for each open file.
    shown: HashMap<PathBuf, Vec<PathBuf>>,
    stale: Vec<PathBuf>,
    /// The folder the editor works in.
    root: Option<PathBuf>,
}
/// A name in a file: its line and column.
type At = (PathBuf, u32, u32);
/// For names in the source, where what they stand for gets its name.
type Origins = HashMap<At, At>;

pub fn serve() -> Result<u8, String> {
    let (send, inbox) = mpsc::channel();
    std::thread::spawn(move || {
        let mut input = std::io::stdin().lock();
        while let Some(m) = read(&mut input) {
            if send.send(m).is_err() {
                break;
            }
        }
    });
    let mut s = Server::default();
    let mut ending = false;
    let mut next = None;
    loop {
        let Some(m) = next.take().or_else(|| inbox.recv().ok()) else { return Ok(1) };
        let (method, id, p) = (m.get("method").str(), m.get("id"), m.get("params"));
        match method {
            "exit" => return Ok(!ending as u8),
            "shutdown" => ending = true,
            _ => {}
        }
        let r = match method {
            "textDocument/rename" => s.rename(&path(p.get("textDocument").get("uri").str()), p).map_err(|m| (-32803.0, m)),
            _ => s.handle(method, p).ok_or_else(|| (-32601.0, format!("{method} is not supported"))),
        };
        if *id != Json::Null {
            write(match r {
                Ok(r) => obj([("jsonrpc", "2.0".into()), ("id", id.clone()), ("result", r)]),
                Err((code, m)) => obj([("jsonrpc", "2.0".into()), ("id", id.clone()), ("error", obj([("code", Json::Num(code)), ("message", m.into())]))]),
            });
        }
        // While someone is typing, only the newest text matters.
        while next.is_none() && !s.stale.is_empty() {
            match inbox.try_recv() {
                Ok(m) => next = Some(m),
                Err(_) => s.check(),
            }
        }
    }
}
fn read(r: &mut impl BufRead) -> Option<Json> {
    let mut size = 0;
    loop {
        let mut l = String::new();
        if r.read_line(&mut l).ok()? == 0 {
            return None;
        }
        let l = l.trim();
        if l.is_empty() {
            break;
        }
        if let Some((k, v)) = l.split_once(':') {
            if k.eq_ignore_ascii_case("content-length") {
                size = v.trim().parse().ok()?;
            }
        }
    }
    let mut b = vec![];
    r.take(size).read_to_end(&mut b).ok()?;
    Json::parse(std::str::from_utf8(&b).ok()?)
}
fn write(m: Json) {
    let t = m.to_string();
    let mut o = std::io::stdout().lock();
    let _ = write!(o, "Content-Length: {}\r\n\r\n{t}", t.len());
    let _ = o.flush();
}
fn path(uri: &str) -> PathBuf {
    let p = uri.strip_prefix("file://").unwrap_or(uri);
    let (mut o, b, mut i) = (vec![], p.as_bytes(), 0);
    while i < b.len() {
        let hex = |h: &[u8]| u8::from_str_radix(std::str::from_utf8(h).ok()?, 16).ok();
        match (b[i], b.get(i + 1..i + 3).and_then(hex)) {
            (b'%', Some(c)) => {
                o.push(c);
                i += 3;
            }
            (c, _) => {
                o.push(c);
                i += 1;
            }
        }
    }
    let p = String::from_utf8_lossy(&o).into_owned();
    // `/c:/folder` on Windows.
    match p.strip_prefix('/') {
        Some(rest) if cfg!(windows) && rest.as_bytes().get(1) == Some(&b':') => rest.into(),
        _ => p.into(),
    }
}
fn uri(p: &Path) -> Json {
    let mut o = String::from("file://");
    let mut p = p.to_string_lossy().into_owned();
    if cfg!(windows) {
        p = format!("/{}", p.trim_start_matches(r"\\?\").replace('\\', "/"));
    }
    for b in p.bytes() {
        if b.is_ascii_alphanumeric() || b"/-_.~".contains(&b) {
            o.push(b as char);
        } else {
            o += &format!("%{b:02X}");
        }
    }
    o.into()
}
/// Editors count lines from 0, and in a line UTF-16 units.
fn place(text: &str, line: u32, col: u32) -> Json {
    let l = text.lines().nth(line as usize - 1).unwrap_or("");
    let n = l.char_indices().take_while(|c| c.0 + 1 < col as usize).map(|c| c.1.len_utf16() as u32).sum::<u32>();
    obj([("line", (line - 1).into()), ("character", n.into())])
}
/// The other way round: the byte in a line that an editor means.
fn byte_at(line: &str, ch: u32) -> usize {
    let mut units = 0;
    line.char_indices().find(|c| {
        let here = units >= ch;
        units += c.1.len_utf16() as u32;
        here
    }).map_or(line.len(), |c| c.0)
}
fn range(text: &str, at: Pos, len: usize) -> Json {
    obj([("start", place(text, at.line, at.col)), ("end", place(text, at.line, at.col + len as u32))])
}
type Span = (lex::Tok, usize, usize);

/// Checks a file. None after a mistake in the compiler, which must not take the
/// editor's help away.
fn look(open: &HashMap<PathBuf, String>, file: &Path) -> Option<(Loaded, Notes, Vec<Error>)> {
    let o = Opts { open: open.clone(), ..Opts::default() };
    let mut l = Loaded { notes: Some(Default::default()), ..Loaded::default() };
    let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| crate::load(&mut l, file, "check", &o)));
    let errs = match r.ok()? {
        Ok(Ok(_)) => vec![],
        Ok(Err(e)) => e,
        Err(e) => vec![e],
    };
    let notes = l.notes.take().map(|n| std::mem::take(&mut *n.borrow_mut())).unwrap_or_default();
    Some((l, notes, errs))
}
/// Every name in a text, with its place.
fn names(text: &str) -> Vec<(u32, u32, &'static str)> {
    tokens(text).iter().filter_map(|t| if let K::Ident(n) = t.0.k { Some((t.0.pos.line, t.0.pos.col, n.str())) } else { None }).collect()
}
/// Adds what one check found out. Names that stand for different things, as in
/// functions for several types, get a place that is nowhere.
fn origins(l: &Loaded, notes: &Notes, out: &mut Origins) {
    let all: Vec<_> = l.texts.iter().zip(&l.is_std).map(|(t, std)| if *std { vec![] } else { names(t) }).collect();
    // Declarations are recorded where they begin, fields where the point is.
    let find = |p: Pos, name: &str| -> At {
        let list = &all[p.file as usize];
        let from = list.partition_point(|t| (t.0, t.1) < (p.line, p.col));
        let (line, col) = list[from..].iter().find(|t| t.2 == name).map_or((p.line, p.col), |t| (t.0, t.1));
        (l.paths[p.file as usize].clone(), line, col)
    };
    for n in &notes.list {
        let Some(def) = n.def.filter(|d| d.line > 0) else { continue };
        let def = find(def, &n.name);
        for at in [find(n.pos, &n.name), def.clone()] {
            if l.is_std[n.pos.file as usize] || out.get(&at).is_some_and(|d| *d == def) {
                continue;
            }
            let new = if out.contains_key(&at) { (PathBuf::new(), 0, 0) } else { def.clone() };
            out.insert(at, new);
        }
    }
}

impl Server {
    fn text(&self, p: &Path) -> Option<String> {
        self.open.get(p).cloned().or_else(|| std::fs::read_to_string(p).ok())
    }
    fn handle(&mut self, method: &str, p: &Json) -> Option<Json> {
        let file = path(p.get("textDocument").get("uri").str());
        Some(match method {
            "initialize" => {
                self.root = Some(p.get("rootUri").str()).filter(|u| !u.is_empty()).map(path);
                obj([
                ("capabilities", obj([
                    ("textDocumentSync", 1.into()), // always the whole text
                    ("hoverProvider", true.into()),
                    ("definitionProvider", true.into()),
                    ("referencesProvider", true.into()),
                    ("documentHighlightProvider", true.into()),
                    ("renameProvider", true.into()),
                    ("codeActionProvider", true.into()),
                    ("documentFormattingProvider", true.into()),
                    ("documentSymbolProvider", true.into()),
                    ("completionProvider", obj([("triggerCharacters", vec![".".into()].into())])),
                    ("semanticTokensProvider", obj([
                        ("legend", obj([("tokenTypes", KINDS.iter().map(|k| (*k).into()).collect::<Vec<_>>().into()), ("tokenModifiers", vec![].into())])),
                        ("full", true.into()),
                    ])),
                ])),
                ("serverInfo", obj([("name", "claudium".into()), ("version", env!("CARGO_PKG_VERSION").into())])),
                ])
            }
            "shutdown" => Json::Null,
            "textDocument/didOpen" => {
                self.open.insert(file.clone(), p.get("textDocument").get("text").str().into());
                self.changed();
                Json::Null
            }
            "textDocument/didChange" => {
                if let Some(c) = p.get("contentChanges").list().last() {
                    self.open.insert(file, c.get("text").str().into());
                    self.changed();
                }
                Json::Null
            }
            "textDocument/didSave" => {
                self.changed();
                Json::Null
            }
            "textDocument/didClose" => {
                self.open.remove(&file);
                self.known.remove(&file);
                self.stale.retain(|f| *f != file);
                self.report(&file, vec![]);
                Json::Null
            }
            "textDocument/hover" => self.hover(&file, p).unwrap_or(Json::Null),
            "textDocument/definition" => self.definition(&file, p).unwrap_or(Json::Null),
            "textDocument/references" => self.references(&file, p, false).unwrap_or(Json::Null),
            "textDocument/documentHighlight" => self.references(&file, p, true).unwrap_or(Json::Null),
            "textDocument/codeAction" => {
                let text = self.text(&file)?;
                p.get("context").get("diagnostics").list().iter().filter_map(|d| quick_fix(&text, &file, d)).collect::<Vec<_>>().into()
            }
            "textDocument/completion" => self.complete(&file, p).unwrap_or(Json::Null),
            "textDocument/formatting" => {
                let text = self.text(&file)?;
                match fmt::format(&text, 0) {
                    Ok(new) if new != text => {
                        let all = obj([("start", obj([("line", 0.into()), ("character", 0.into())])), ("end", obj([("line", (text.lines().count() as u32 + 1).into()), ("character", 0.into())]))]);
                        vec![obj([("range", all), ("newText", new.into())])].into()
                    }
                    Ok(_) => vec![].into(),
                    // The problem is on display already.
                    Err(_) => Json::Null,
                }
            }
            "textDocument/documentSymbol" => {
                let text = self.text(&file)?;
                let all = doc::items(&text).unwrap_or_default();
                all.into_iter().map(|i| {
                    let r = range(&text, i.at, i.name.len());
                    obj([("name", i.name.into()), ("kind", i.kind.into()), ("range", r.clone()), ("selectionRange", r)])
                }).collect::<Vec<_>>().into()
            }
            "textDocument/semanticTokens/full" => obj([("data", colors(&self.text(&file)?).into())]),
            _ => return None,
        })
    }
    /// One change can matter to every file that is open.
    fn changed(&mut self) {
        self.stale = self.open.keys().cloned().collect();
        self.stale.sort();
    }
    fn check(&mut self) {
        let Some(file) = self.stale.pop() else { return };
        let Some((l, notes, errs)) = look(&self.open, &file) else { return };
        let mut all: Vec<(PathBuf, Json)> = vec![];
        for e in errs {
            let at = e.pos.file as usize;
            // Problems in the library are problems of whoever uses it.
            let (p, text, pos) = match l.paths.get(at) {
                Some(p) if !l.is_std[at] && e.pos.line > 0 => (p.clone(), &l.texts[at], e.pos),
                _ => (file.clone(), l.texts.get(1).unwrap_or(&l.texts[0]), Pos { file: 1, line: 1, col: 1 }),
            };
            let len = text.lines().nth(pos.line as usize - 1).and_then(|l| l.get(pos.col as usize - 1..)).map_or(1, |l| l.bytes().take_while(|b| b.is_ascii_alphanumeric() || *b == b'_').count().max(1));
            let msg = match e.help {
                Some(h) => format!("{}\nhelp: {h}", e.msg),
                None => e.msg,
            };
            all.push((p, obj([("range", range(text, pos, len)), ("severity", 1.into()), ("source", "claudium".into()), ("message", msg.into())])));
        }
        self.report(&file, all);
        // After a syntax error nothing is known; what was known before helps more.
        if !notes.list.is_empty() {
            self.known.insert(file, (l, notes));
        }
    }
    fn report(&mut self, file: &Path, all: Vec<(PathBuf, Json)>) {
        let mut files: Vec<PathBuf> = all.iter().map(|a| a.0.clone()).chain([file.to_path_buf()]).collect();
        files.sort();
        files.dedup();
        for old in self.shown.insert(file.to_path_buf(), files.clone()).unwrap_or_default() {
            if !files.contains(&old) {
                files.push(old);
            }
        }
        for f in files {
            let list: Vec<Json> = all.iter().filter(|a| a.0 == f).map(|a| a.1.clone()).collect();
            write(obj([("jsonrpc", "2.0".into()), ("method", "textDocument/publishDiagnostics".into()), ("params", obj([("uri", uri(&f)), ("diagnostics", list.into())]))]));
        }
    }
    /// The token at the cursor, which may also be just after it.
    fn token(&self, file: &Path, p: &Json) -> Option<(String, Span)> {
        let text = self.text(file)?;
        let (line, ch) = (p.get("position").get("line").num(), p.get("position").get("character").num());
        let l = text.lines().nth(line as usize)?;
        let col = byte_at(l, ch);
        let at = l.as_ptr() as usize - text.as_ptr() as usize + col;
        // In strings, the tokens between { and } count.
        let t = tokens(&text).into_iter().filter(|t| matches!(t.0.k, K::Ident(_)) && t.1 <= at && at <= t.2).next_back()?;
        Some((text, t))
    }
    fn note(&self, file: &Path, p: &Json) -> Option<(&Loaded, String, Span, Note)> {
        let (text, t) = self.token(file, p)?;
        let K::Ident(n) = t.0.k else { return None };
        let (l, notes) = self.known.get(file)?;
        // The text may have changed since, so the nearest use of the same name counts.
        let near = |x: &&Note| (x.pos.line.abs_diff(t.0.pos.line), x.pos.col.abs_diff(t.0.pos.col));
        let note = notes.list.iter().filter(|x| x.pos.file == 1 && x.name == n.str()).min_by_key(near)?.clone();
        Some((l, text, t, note))
    }
    fn hover(&self, file: &Path, p: &Json) -> Option<Json> {
        let (l, text, t, n) = self.note(file, p)?;
        let mut s = if n.text.is_empty() { String::new() } else { format!("```claudium\n{}\n```", n.text) };
        if let (true, Some(d)) = (n.text.is_empty(), n.def) {
            let i = doc::items(&l.texts[d.file as usize]).ok()?.into_iter().find(|i| i.line == d.line)?;
            s = format!("```claudium\n{}\n```\n{}", i.text, i.notes);
        }
        Some(obj([("contents", obj([("kind", "markdown".into()), ("value", s.into())])), ("range", range(&text, t.0.pos, t.2 - t.1))]))
    }
    fn definition(&self, file: &Path, p: &Json) -> Option<Json> {
        let (l, _, _, n) = self.note(file, p)?;
        let d = n.def.filter(|d| !l.is_std[d.file as usize])?;
        let text = &l.texts[d.file as usize];
        // The name itself comes a little later than the beginning.
        let at = tokens(text).into_iter().map(|t| t.0).find(|t| (t.pos.line, t.pos.col) >= (d.line, d.col) && matches!(t.k, K::Ident(x) if x.str() == n.name)).map_or(d, |t| t.pos);
        Some(obj([("uri", uri(&l.paths[d.file as usize])), ("range", range(text, at, n.name.len()))]))
    }
    /// The name at the cursor, where it is declared, and the origins of names in this
    /// file, or in every file of the folder that has the name.
    fn origin(&self, file: &Path, p: &Json, everywhere: bool) -> Option<(String, At, Origins)> {
        let (_, t) = self.token(file, p)?;
        let K::Ident(n) = t.0.k else { return None };
        let mut known = Origins::new();
        let (l, notes, _) = look(&self.open, file)?;
        origins(&l, &notes, &mut known);
        if everywhere {
            for f in self.others(file).unwrap_or_default() {
                if self.text(&f).is_some_and(|t| t.contains(n.str())) {
                    if let Some((l, notes, _)) = look(&self.open, &f) {
                        origins(&l, &notes, &mut known);
                    }
                }
            }
        }
        let def = known.get(&(file.to_path_buf(), t.0.pos.line, t.0.pos.col)).filter(|d| d.1 > 0)?.clone();
        Some((n.str().into(), def, known))
    }
    fn folder<'a>(&'a self, file: &'a Path) -> Option<&'a Path> {
        self.root.as_deref().filter(|r| file.starts_with(r)).or(file.parent())
    }
    /// The other source files of the folder. None if it holds too much, like a home folder.
    fn others(&self, file: &Path) -> Option<Vec<PathBuf>> {
        let (mut all, mut left) = (vec![], vec![self.folder(file)?.to_path_buf()]);
        let mut seen = 0;
        while let Some(d) = left.pop() {
            for e in std::fs::read_dir(d).into_iter().flatten().flatten() {
                seen += 1;
                if seen > 20_000 {
                    return None;
                }
                let (p, kind) = (e.path(), e.file_type().ok()?);
                if e.file_name().to_string_lossy().starts_with('.') || p == file {
                    continue;
                }
                if kind.is_dir() {
                    left.push(p);
                } else if kind.is_file() && p.extension().is_some_and(|x| x == "cld") {
                    all.push(p);
                }
            }
        }
        all.sort();
        Some(all)
    }
    fn references(&self, file: &Path, p: &Json, here: bool) -> Option<Json> {
        let (name, def, known) = self.origin(file, p, !here)?;
        let bare = p.get("context").get("includeDeclaration") == &Json::Bool(false);
        let all: BTreeSet<&At> = known.iter().filter(|(at, d)| **d == def && !(bare && **at == def) && !(here && at.0 != file)).map(|k| k.0).collect();
        let list = all.into_iter().filter_map(|(f, line, col)| {
            let r = range(&self.text(f)?, Pos { file: 0, line: *line, col: *col }, name.len());
            Some(if here { obj([("range", r)]) } else { obj([("uri", uri(f)), ("range", r)]) })
        });
        Some(list.collect::<Vec<_>>().into())
    }
    /// Either every use gets the new name and means what it meant before, or nothing changes.
    fn rename(&self, file: &Path, p: &Json) -> Result<Json, String> {
        let new = p.get("newName").str();
        let one = lex::spans(new, 0).is_ok_and(|t| matches!(t.as_slice(), [(lex::Tok { k: K::Ident(n), .. }, ..), _] if n.str() == new));
        if !one || WORDS.contains(&new) || TYPES.contains(&new) {
            return Err(format!("`{new}` cannot be a name"));
        }
        let (name, def, known) = self.origin(file, p, true).ok_or("only names that this project declares can change, in code that something uses")?;
        if !self.folder(file).is_some_and(|r| def.0.starts_with(r)) || crate::STD.iter().any(|s| Path::new(s.0) == def.0) {
            return Err(format!("`{name}` is declared outside of this folder"));
        }
        let tree = self.text(&def.0).and_then(|t| crate::parse::parse(&t, 0, false).ok()).ok_or("the file with the declaration has errors")?;
        let outside = tree.externs.iter().flat_map(|e| &e.1).chain(tree.fns.iter().filter(|f| f.export));
        if outside.into_iter().any(|f| f.name.str() == name && f.pos.line == def.1) {
            return Err(format!("other languages know `{name}` by this name"));
        }
        let mut open = self.open.clone();
        let mut files = vec![];
        let mut want: BTreeSet<At> = BTreeSet::new();
        let others = self.others(file).ok_or("this folder holds too many files to look through: open the project's own folder")?;
        for f in others.into_iter().chain([file.to_path_buf()]) {
            let Some(text) = self.text(&f) else { continue };
            let (mut edits, mut out, mut end) = (vec![], String::new(), 0);
            let starts: Vec<usize> = std::iter::once(0).chain(text.match_indices('\n').map(|m| m.0 + 1)).collect();
            let (mut row, mut moved) = (0, 0);
            for (line, col, n) in names(&text) {
                if n != name {
                    continue;
                }
                match known.get(&(f.clone(), line, col)) {
                    Some(d) if *d == def => {}
                    Some(d) if d.1 > 0 => continue,
                    // Files that have nothing to do with this one may use the same name.
                    None if f != def.0 && f != file && !known.iter().any(|k| k.0 .0 == f && *k.1 == def) => continue,
                    _ => return Err(format!("nothing uses the code around {}:{line}:{col} yet, so it is not clear which `{name}` that is", f.display())),
                }
                let at = starts[line as usize - 1] + col as usize - 1;
                out += &text[end..at];
                out += new;
                end = at + name.len();
                edits.push(obj([("range", range(&text, Pos { file: 0, line, col }, name.len())), ("newText", new.into())]));
                if line != row {
                    (row, moved) = (line, 0);
                }
                want.insert((f.clone(), line, (col as i64 + moved) as u32));
                moved += new.len() as i64 - name.len() as i64;
            }
            if !edits.is_empty() {
                out += &text[end..];
                open.insert(f.clone(), out);
                files.push((f, edits));
            }
        }
        // The proof: check everything again with the new name.
        let mut after = Origins::new();
        for (f, _) in &files {
            let count = |open| look(open, f).map(|(l, n, e)| (l, n, e.len()));
            let (Some((_, _, old)), Some((l, notes, now))) = (count(&self.open), count(&open)) else { return Err("the compiler failed".into()) };
            if now > old {
                return Err(format!("with `{new}` this would not compile any more, the name may be in use"));
            }
            origins(&l, &notes, &mut after);
        }
        let to = want.iter().next().and_then(|w| after.get(w)).cloned();
        let same = to.is_some_and(|to| after.iter().filter(|a| *a.1 == to).map(|a| a.0.clone()).collect::<BTreeSet<_>>() == want);
        if !same {
            return Err(format!("`{new}` already stands for something else there"));
        }
        let changes = files.into_iter().map(|(f, e)| (uri(&f).str().to_string(), e.into())).collect();
        Ok(obj([("changes", Json::Obj(changes))]))
    }
    fn complete(&self, file: &Path, p: &Json) -> Option<Json> {
        let text = self.text(file)?;
        let line = text.lines().nth(p.get("position").get("line").num() as usize)?;
        let before = &line[..byte_at(line, p.get("position").get("character").num())];
        let stem = before.trim_end_matches(|c: char| c.is_ascii_alphanumeric() || c == '_');
        let item = |name: &str, kind: u32, detail: &str| obj([("label", name.into()), ("kind", kind.into()), ("detail", detail.into())]);
        let known = self.known.get(file);
        if let Some(b) = stem.strip_suffix('.') {
            let name = b.rsplit(|c: char| !c.is_ascii_alphanumeric() && c != '_').next()?;
            let (_, notes) = known?;
            let at = p.get("position").get("line").num() + 1;
            let ty = notes.list.iter().filter(|n| n.name == name && !n.text.is_empty()).min_by_key(|n| n.pos.line.abs_diff(at))?.text.split_once(": ")?.1.to_string();
            return Some(notes.fields.get(&ty)?.iter().map(|(f, t)| item(f, 5, t)).collect::<Vec<_>>().into());
        }
        let mut out: Vec<(String, Json)> = vec![];
        let mut add = |n: &str, j: Json| {
            if !n.starts_with("__") && !out.iter().any(|o| o.0 == n) {
                out.push((n.into(), j));
            }
        };
        let mut texts = vec![text.clone(), STD[0].1.to_string()];
        if let Some((l, _)) = known {
            texts.extend(l.links.get(1).into_iter().flatten().map(|f| l.texts[*f as usize].clone()));
        }
        for t in &texts {
            for i in doc::items(t).unwrap_or_default() {
                add(&i.name, item(&i.name, if i.kind == 12 { 3 } else { 22 }, &i.text));
            }
        }
        for n in known.iter().flat_map(|k| &k.1.list).filter(|n| n.pos.file == 1 && !n.text.is_empty()) {
            add(&n.name, item(&n.name, 6, &n.text));
        }
        WORDS.iter().for_each(|w| add(w, item(w, 14, "")));
        Some(out.into_iter().map(|o| o.1).collect::<Vec<_>>().into())
    }
}
/// What the help of an error says to do, as something the editor can do.
fn quick_fix(text: &str, file: &Path, problem: &Json) -> Option<Json> {
    let help = problem.get("message").str().rsplit_once("\nhelp: ")?.1;
    let (title, at, new) = if let Some(rest) = help.strip_prefix("add `import") {
        // After the last import, or else before everything but the comments at the top.
        let line = format!("import{}", rest.split('`').next()?);
        let last = text.lines().enumerate().filter(|l| l.1.starts_with("import ")).last().map(|l| l.0 + 1);
        let top = text.lines().take_while(|l| l.starts_with("//") && !l.starts_with("///")).count();
        let at = obj([("line", (last.unwrap_or(top) as u32).into()), ("character", 0.into())]);
        (format!("Add `{line}`"), obj([("start", at.clone()), ("end", at)]), format!("{line}\n"))
    } else {
        let name = help.strip_prefix("did you mean `")?.strip_suffix("`?")?;
        (format!("Change to `{name}`"), problem.get("range").clone(), name.to_string())
    };
    let edit = obj([("range", at), ("newText", new.into())]);
    Some(obj([
        ("title", title.into()),
        ("kind", "quickfix".into()),
        ("diagnostics", vec![problem.clone()].into()),
        ("edit", obj([("changes", Json::Obj(vec![(uri(file).str().to_string(), vec![edit].into())]))])),
    ]))
}
const WORDS: [&str; 30] = [
    "fn", "let", "var", "mut", "move", "if", "else", "while", "for", "in", "return", "break", "continue", "struct", "enum",
    "match", "import", "extern", "const", "test", "bench", "as", "is", "by", "true", "false", "unsafe", "interface", "impl", "export",
];
const TYPES: [&str; 14] = ["bool", "i8", "i16", "i32", "i64", "u8", "u16", "u32", "u64", "f32", "f64", "str", "ptr", "never"];
const KINDS: [&str; 7] = ["keyword", "string", "number", "comment", "function", "type", "variable"];

/// All tokens, with those inside strings after the string they are in.
fn tokens(text: &str) -> Vec<Span> {
    let mut starts = vec![0];
    starts.extend(text.bytes().enumerate().filter(|b| b.1 == b'\n').map(|b| b.0 + 1));
    fn inside(t: &lex::Tok, starts: &[usize], out: &mut Vec<Span>) {
        let K::Str(parts) = &t.k else { return };
        for p in parts {
            if let lex::StrPart::Toks(l, _) = p {
                for t in l {
                    if let K::Ident(n) = t.k {
                        let at = starts[t.pos.line as usize - 1] + t.pos.col as usize - 1;
                        out.push((t.clone(), at, at + n.str().len()));
                    }
                    inside(t, starts, out);
                }
            }
        }
    }
    let mut out = vec![];
    for t in lex::spans(text, 0).unwrap_or_default() {
        out.push(t.clone());
        inside(&t.0, &starts, &mut out);
    }
    out
}
/// Kinds of tokens for highlighting: for each one the distance in lines and
/// characters from the last, its length, its kind, and 0.
fn colors(text: &str) -> Vec<Json> {
    let toks = tokens(text);
    let mut all: Vec<(usize, usize, u32)> = vec![];
    let mut end = 0;
    for (i, (t, from, to)) in toks.iter().enumerate() {
        // Comments are in between.
        if *from > end {
            let gap = &text[end..*from];
            let mut at = 0;
            while let Some(c) = gap[at..].find("//") {
                let len = gap[at + c..].find('\n').unwrap_or(gap.len() - at - c);
                all.push((end + at + c, end + at + c + len, 3));
                at += c + len;
            }
        }
        end = end.max(*to);
        let next = toks.get(i + 1).map(|t| &t.0.k);
        let kind = match t.k {
            K::Str(_) | K::Char(_) => 1,
            K::Int(_) | K::Float(_) => 2,
            K::Ident(n) if TYPES.contains(&n.str()) || n.str().starts_with(|c: char| c.is_ascii_uppercase()) => 5,
            K::Ident(n) if WORDS.contains(&n.str()) && next != Some(&K::LParen) => 0,
            K::Ident(_) if matches!(next, Some(K::LParen | K::ColonColon)) => 4,
            K::Ident(_) => 6,
            _ if text[*from..*to].starts_with(|c: char| c.is_ascii_alphabetic()) => 0,
            _ => continue,
        };
        all.push((*from, *to, kind));
    }
    // Strings are cut where a name inside them begins: pieces must not overlap.
    let mut cut: Vec<(usize, usize, u32)> = vec![];
    for (a, b, k) in all {
        if let Some(l) = cut.last_mut().filter(|l| l.1 > a) {
            let rest = (b, l.1, l.2);
            l.1 = a;
            cut.push((a, b, k));
            cut.push(rest);
        } else {
            cut.push((a, b, k));
        }
    }
    let mut out = vec![];
    let (mut start, mut last, mut from) = (0usize, 0u32, 0usize);
    let units = |s: &str| s.encode_utf16().count() as u32;
    for (a, b, k) in cut {
        // Text over several lines counts line by line.
        let mut a = a;
        for piece in text[a..b].split_inclusive('\n') {
            let shown = piece.trim_end_matches(['\n', '\r']);
            let new = text[from..a].matches('\n').count() as u32;
            if new > 0 {
                start = text[..a].rfind('\n').unwrap() + 1;
                last = 0;
            }
            let col = units(&text[start..a]);
            if !shown.is_empty() {
                out.extend([new, col - last, units(shown), k, 0].map(Json::from));
                (last, from) = (col, a);
            }
            a += piece.len();
        }
    }
    out
}
