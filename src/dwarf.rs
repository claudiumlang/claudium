//! What gdb and perf read from an executable: function names, which line each
//! instruction comes from, and how to find the caller of a function. Also the
//! smaller table that a program itself reads to show the calls before a panic.
use crate::ast::Sym;
use crate::ir::*;
use crate::x64::vars::{number, Shown, Vars};
use crate::x64::{Code, Info};

/// The name in the source, without the number that makes it unique.
pub fn name(s: &str) -> &str {
    s.rsplit_once('.').map_or(s, |x| x.0)
}
fn u32s(o: &mut Vec<u8>, xs: &[u32]) {
    xs.iter().for_each(|x| o.extend(x.to_le_bytes()));
}
fn uleb(o: &mut Vec<u8>, mut x: u64) {
    while x > 127 {
        o.push(x as u8 | 128);
        x >>= 7;
    }
    o.push(x as u8);
}
pub fn sleb(o: &mut Vec<u8>, mut x: i64) {
    while !(-64..64).contains(&x) {
        o.push(x as u8 | 128);
        x >>= 7;
    }
    o.push(x as u8 & 127);
}
fn text(o: &mut Vec<u8>, s: &str) {
    o.extend(s.bytes().filter(|b| *b != 0));
    o.push(0);
}

/// Read by `__show_calls` in `std/prelude.cld`. All offsets are from the start:
/// counts of functions and lines, address of the code, offsets of the lines and
/// the files; then the functions, lines, files and names.
pub fn calls(m: &Module, c: &Code, code: u64) -> Vec<u8> {
    let (nf, nl) = (c.infos.len() as u32, c.lines.len() as u32);
    let lines = 24 + nf * 20;
    let files = lines + nl * 12;
    let mut names = files + m.files.len() as u32 * 8;
    let mut o = Vec::with_capacity(names as usize + 1024);
    u32s(&mut o, &[nf, nl]);
    o.extend(code.to_le_bytes());
    u32s(&mut o, &[lines, files]);
    let mut texts = String::new();
    let mut put = |s: &str| {
        let at = names;
        names += s.len() as u32;
        texts.push_str(s);
        [at, s.len() as u32]
    };
    for i in &c.infos {
        let f = &m.funcs[i.f as usize];
        // Library functions are walked through but not shown.
        let [at, len] = put(if f.lib { "" } else { name(&f.name) });
        u32s(&mut o, &[i.start, i.end, i.frame, at, len]);
    }
    c.lines.iter().for_each(|(at, p)| u32s(&mut o, &[*at, p.file, p.line]));
    for f in &m.files {
        let x = put(f);
        u32s(&mut o, &x);
    }
    o.extend(texts.bytes());
    o
}

/// The sections, as (name, type, contents).
pub fn sections(m: &Module, c: &Code, code: u64) -> Vec<(&'static str, u32, Vec<u8>)> {
    let dir = std::env::current_dir().map(|d| d.display().to_string()).unwrap_or_default();

    let (mut syms, mut strs) = (vec![0u8; 24], vec![0u8]);
    let mut info = vec![];
    u32s(&mut info, &[0]);
    info.extend([5, 0, 1, 8]);
    u32s(&mut info, &[0]);
    info.push(1);
    text(&mut info, "claudium");
    info.extend([0x1C, 0]); // shown the way Rust is, which gdb knows enums and text of
    text(&mut info, m.files.get(1).map_or("", |f| f));
    text(&mut info, &dir);
    info.extend(code.to_le_bytes());
    info.extend((c.b.len() as u64).to_le_bytes());
    u32s(&mut info, &[0]);
    let mut tree = Tree { code, shapes: types(&mut info, &m.shapes), info, places: vec![], ranges: vec![] };

    let mut frame = vec![];
    // Where every caller is found: the address to return to is on the stack.
    let cie = [&[0xFF, 0xFF, 0xFF, 0xFF, 4, 0, 8, 0, 1, 0x78, 16, 0x0C, 7, 8, 0x90, 1][..], &[0; 4]].concat();
    u32s(&mut frame, &[cie.len() as u32]);
    frame.extend(cie);

    for i in &c.infos {
        let f = &m.funcs[i.f as usize];
        let n = name(&f.name);
        let (at, len) = (code + i.start as u64, (i.end - i.start) as u64);
        u32s(&mut syms, &[strs.len() as u32]);
        syms.extend([2, 0, 1, 0]); // a local function in section 1
        syms.extend(at.to_le_bytes());
        syms.extend(len.to_le_bytes());
        text(&mut strs, n);

        let line = c.lines.partition_point(|l| l.0 < i.start);
        let decl = c.lines.get(line).filter(|l| l.0 == i.start && l.1.line > 0);
        let gives = f.gives.filter(|_| decl.is_some());
        tree.info.push(if gives.is_some() { 2 } else if decl.is_some() { 3 } else { 4 });
        text(&mut tree.info, n);
        tree.info.extend(at.to_le_bytes());
        u32s(&mut tree.info, &[len as u32]);
        if let Some((_, p)) = decl {
            uleb(&mut tree.info, p.file as u64);
            uleb(&mut tree.info, p.line as u64);
            tree.info.extend([1, 0x9C]); // the frame starts where that of the caller ends
            if let Some(t) = gives {
                u32s(&mut tree.info, &[tree.shapes[t as usize]]);
            }
            tree.vars(f, i, &c.vars);
            tree.info.push(0);
        }

        let mut e = vec![];
        u32s(&mut e, &[0]);
        e.extend(at.to_le_bytes());
        e.extend(len.to_le_bytes());
        let mut now = i.start;
        let mut go = |e: &mut Vec<u8>, to: u32| {
            e.push(4);
            u32s(e, &[to - now]);
            now = to;
        };
        go(&mut e, i.lowered);
        e.push(0x0E);
        uleb(&mut e, i.frame as u64 + 8);
        go(&mut e, i.body);
        for (r, o) in &i.saved {
            e.push(0x80 | number(*r));
            uleb(&mut e, (i.frame as u64 + 8 - *o as u64) / 8);
        }
        for r in &i.rets {
            go(&mut e, *r);
            e.extend([0x0A, 0x0E, 8]);
            go(&mut e, *r + 1);
            e.push(0x0B);
        }
        e.resize((e.len() + 4).div_ceil(8) * 8 - 4, 0);
        u32s(&mut frame, &[e.len() as u32]);
        frame.extend(e);
    }
    let Tree { mut info, places, ranges, .. } = tree;
    info.push(0);
    let n = info.len() as u32 - 4;
    info[..4].copy_from_slice(&n.to_le_bytes());

    // Line numbers: a program for a small machine that adds to address and line.
    let mut head = vec![1u8, 1, 1, -5i8 as u8, 14, 13, 0, 1, 1, 1, 1, 0, 0, 0, 1, 0, 0, 1];
    // One folder, then files that are all in it: which attributes they have, in what form.
    head.extend([1, 1, 8, 1]);
    text(&mut head, &dir);
    head.extend([1, 1, 8]);
    uleb(&mut head, m.files.len() as u64);
    m.files.iter().for_each(|f| text(&mut head, f));
    let mut prog = vec![];
    // Code that nobody wrote ends a sequence, so it does not count as part of
    // the line before it.
    let mut open: Option<(u32, u32, i64)> = None;
    for (to, p) in &c.lines {
        if p.line == 0 {
            if let Some((at, ..)) = open.take() {
                prog.push(2);
                uleb(&mut prog, (to - at) as u64);
                prog.extend([0, 1, 1]);
            }
            continue;
        }
        let (at, mut file, line) = open.unwrap_or_else(|| {
            prog.extend([0, 9, 2]);
            prog.extend((code + *to as u64).to_le_bytes());
            (*to, 1, 1)
        });
        if p.file != file {
            prog.push(4);
            uleb(&mut prog, p.file as u64);
            file = p.file;
        }
        let (da, dl) = (to - at, p.line as i64 - line);
        let short = (dl + 5) + 14 * da as i64 + 13;
        if (-5..9).contains(&dl) && short < 256 {
            prog.push(short as u8);
        } else {
            prog.push(3);
            sleb(&mut prog, dl);
            prog.push(2);
            uleb(&mut prog, da as u64);
            prog.push(1);
        }
        open = Some((*to, file, p.line as i64));
    }
    if let Some((at, ..)) = open {
        prog.push(2);
        uleb(&mut prog, c.b.len() as u64 - at as u64);
        prog.extend([0, 1, 1]);
    }
    let mut lines = vec![];
    u32s(&mut lines, &[(4 + 4 + head.len() + prog.len()) as u32]);
    lines.extend([5, 0, 8, 0]);
    u32s(&mut lines, &[head.len() as u32]);
    lines.extend(head);
    lines.extend(prog);

    let mut all = vec![(".symtab", 2, syms), (".strtab", 3, strs), (".debug_abbrev", 1, ABBREV.to_vec()), (".debug_info", 1, info), (".debug_line", 1, lines), (".debug_frame", 1, frame)];
    for (name, b) in [(".debug_loclists", places), (".debug_rnglists", ranges)] {
        if !b.is_empty() {
            let mut o = vec![];
            u32s(&mut o, &[b.len() as u32 + 8]);
            o.extend([5, 0, 8, 0, 0, 0, 0, 0]);
            o.extend(b);
            all.push((name, 1, o));
        }
    }
    all
}

/// The kinds of entries in `.debug_info`: number, tag, has children, then pairs of
/// attribute and form.
#[rustfmt::skip]
const ABBREV: &[u8] = &[
    1, 0x11, 1, 0x25, 8, 0x13, 5, 0x03, 8, 0x1B, 8, 0x11, 1, 0x12, 7, 0x10, 0x17, 0, 0, // everything
    2, 0x2E, 1, 0x03, 8, 0x11, 1, 0x12, 6, 0x3A, 15, 0x3B, 15, 0x3F, 0x19, 0x40, 0x18, 0x49, 0x13, 0, 0, // function with result
    3, 0x2E, 1, 0x03, 8, 0x11, 1, 0x12, 6, 0x3A, 15, 0x3B, 15, 0x3F, 0x19, 0x40, 0x18, 0, 0,
    4, 0x2E, 0, 0x03, 8, 0x11, 1, 0x12, 6, 0, 0, // of the library
    5, 0x05, 0, 0x03, 8, 0x49, 0x13, 0x02, 0x18, 0, 0, // parameter: in one place, in several, or nowhere
    6, 0x05, 0, 0x03, 8, 0x49, 0x13, 0x02, 0x17, 0, 0,
    7, 0x05, 0, 0x03, 8, 0x49, 0x13, 0, 0,
    8, 0x34, 0, 0x03, 8, 0x49, 0x13, 0x02, 0x18, 0, 0, // the same for variables
    9, 0x34, 0, 0x03, 8, 0x49, 0x13, 0x02, 0x17, 0, 0,
    10, 0x34, 0, 0x03, 8, 0x49, 0x13, 0, 0,
    11, 0x0B, 1, 0x11, 1, 0x12, 6, 0, 0, // block, together or with rare code elsewhere
    12, 0x0B, 1, 0x55, 0x17, 0, 0,
    13, 0x24, 0, 0x03, 8, 0x3E, 11, 0x0B, 11, 0, 0, // number
    14, 0x0F, 0, 0x49, 0x13, 0, 0, // address of something, of anything
    15, 0x0F, 0, 0, 0,
    16, 0x13, 1, 0x03, 8, 0x0B, 15, 0, 0, // struct, union, field
    17, 0x17, 1, 0x03, 8, 0x0B, 15, 0, 0,
    18, 0x0D, 0, 0x03, 8, 0x49, 0x13, 0x38, 15, 0, 0,
    19, 0x01, 1, 0x49, 0x13, 0, 0, // array, its length
    20, 0x21, 0, 0x37, 15, 0, 0,
    21, 0x04, 1, 0x03, 8, 0x0B, 15, 0, 0, // plain enum, its names
    22, 0x28, 0, 0x03, 8, 0x1C, 15, 0, 0,
    23, 0x33, 1, 0x15, 0x13, 0, 0, // enum with data: the parts, the number that tells, one part
    24, 0x0D, 0, 0x49, 0x13, 0x38, 15, 0x34, 0x19, 0, 0,
    25, 0x19, 1, 0x16, 15, 0, 0,
    0,
];

/// Describes all types. Gives where each one is.
fn types(o: &mut Vec<u8>, all: &[Shape]) -> Vec<u32> {
    let mut at = vec![];
    // They mention each other in any order.
    let mut fix = vec![];
    for s in all {
        at.push(o.len() as u32);
        let mut to = |o: &mut Vec<u8>, t: u32| {
            fix.push((o.len(), t));
            o.extend([0; 4]);
        };
        let named = |o: &mut Vec<u8>, k: u8| {
            o.push(k);
            text(o, &s.name);
            uleb(o, s.size as u64);
        };
        match &s.k {
            ShapeK::Number(k) => {
                o.push(13);
                text(o, &s.name);
                o.extend([*k, s.size as u8]);
            }
            ShapeK::Address(None) => o.push(15),
            ShapeK::Address(Some(t)) => {
                o.push(14);
                to(o, *t);
            }
            ShapeK::Array(t, n) => {
                o.push(19);
                to(o, *t);
                o.push(20);
                uleb(o, *n);
                o.push(0);
            }
            ShapeK::Fields(list, union) => {
                named(o, if *union { 17 } else { 16 });
                for (n, t, off) in list {
                    o.push(18);
                    text(o, n);
                    to(o, *t);
                    uleb(o, *off as u64);
                }
                o.push(0);
            }
            ShapeK::Names(list) => {
                named(o, 21);
                for (i, n) in list.iter().enumerate() {
                    o.push(22);
                    text(o, n);
                    uleb(o, i as u64);
                }
                o.push(0);
            }
            ShapeK::Variants(tag, list) => {
                named(o, 16);
                o.push(23);
                let next = o.len() as u32 + 4;
                u32s(o, &[next]);
                o.push(24);
                to(o, *tag);
                o.push(0);
                for (i, (n, t)) in list.iter().enumerate() {
                    o.push(25);
                    uleb(o, i as u64);
                    o.push(18);
                    text(o, n);
                    to(o, *t);
                    o.extend([0, 0]); // at the start; no more in this part
                }
                o.extend([0, 0]);
            }
        }
    }
    for (p, t) in fix {
        o[p..p + 4].copy_from_slice(&at[t as usize].to_le_bytes());
    }
    at
}

struct Tree {
    /// The address of the code.
    code: u64,
    info: Vec<u8>,
    /// Where each type is in there.
    shapes: Vec<u32>,
    /// What goes in `.debug_loclists` and `.debug_rnglists`, after 12 bytes.
    places: Vec<u8>,
    ranges: Vec<u8>,
}
impl Tree {
    /// What is inside a function. Each name is in a block from where it is declared, as in
    /// Rust, so that nothing is shown too early and a second one with the same name hides
    /// the first.
    fn vars(&mut self, f: &Func, i: &Info, all: &Vars) {
        if f.marks.is_empty() {
            return;
        }
        let (shown, marks) = (&all.all[i.vars as usize..], &all.marks[i.marks as usize..]);
        let names = f.marks.iter().filter_map(|m| if let Mark::Var(v) = m.2 { Some(v) } else { None });
        for v in names.filter(|v| f.vars[*v as usize].param) {
            self.var(&f.vars[v as usize], &shown[v as usize], all, &[(i.start, i.end)]);
        }
        let mut ends = vec![marks[f.marks.len()]];
        let mut last = vec![[0; 2]; f.marks.len()];
        for (k, m) in f.marks.iter().enumerate().rev() {
            match m.2 {
                Mark::Close => ends.push(marks[k]),
                Mark::Open => drop(ends.pop()),
                Mark::Var(_) => last[k] = *ends.last().unwrap(),
            }
        }
        // For each scope of the source, how many blocks it has open.
        let mut open = vec![0];
        let mut here: Vec<Sym> = vec![];
        let mut from = [u32::MAX; 2];
        for (k, m) in f.marks.iter().enumerate() {
            match m.2 {
                Mark::Open => {
                    open.push(0);
                    here.clear();
                }
                Mark::Close => {
                    let n = open.pop().unwrap();
                    self.info.resize(self.info.len() + n, 0);
                    here.clear();
                }
                Mark::Var(v) => {
                    let v = v as usize;
                    let (a, b) = (marks[k], last[k]);
                    let both = [(a[0], b[0]), (a[1], b[1])];
                    let joined = [(a[0], b[1])];
                    let parts = match both.map(|p| p.0 < p.1) {
                        [true, true] if b[0] == a[1] => &joined,
                        [true, true] => &both[..],
                        [true, false] => &both[..1],
                        [false, true] => &both[1..],
                        [false, false] => continue,
                    };
                    if f.vars[v].param {
                        continue;
                    }
                    if here.is_empty() || from != a || here.contains(&f.vars[v].name) {
                        self.block(parts);
                        *open.last_mut().unwrap() += 1;
                        here.clear();
                        from = a;
                    }
                    here.push(f.vars[v].name);
                    self.var(&f.vars[v], &shown[v], all, parts);
                }
            }
        }
        self.info.resize(self.info.len() + open[0], 0);
    }
    fn block(&mut self, parts: &[(u32, u32)]) {
        if let [(a, b)] = *parts {
            self.info.push(11);
            self.info.extend((self.code + a as u64).to_le_bytes());
            u32s(&mut self.info, &[b - a]);
            return;
        }
        self.info.push(12);
        u32s(&mut self.info, &[self.ranges.len() as u32 + 12]);
        for (a, b) in parts {
            self.ranges.push(4);
            uleb(&mut self.ranges, *a as u64);
            uleb(&mut self.ranges, *b as u64);
        }
        self.ranges.push(0);
    }
    /// A variable with a name between these addresses.
    fn var(&mut self, v: &Var, places: &Shown, all: &Vars, scope: &[(u32, u32)]) {
        let parts = |r: (u32, u32)| &all.parts[r.0 as usize..r.1 as usize];
        let code = |r: (u32, u32)| &all.code[r.0 as usize..r.1 as usize];
        let meets = |p: &(u32, u32)| scope.iter().any(|s| p.0 < s.1 && s.0 < p.1);
        let always = |p: &[(u32, u32)]| p.is_empty() || scope.iter().all(|s| p.iter().any(|p| p.0 <= s.0 && s.1 <= p.1));
        let o = &mut self.info;
        let at = o.len();
        o.push(if v.param { 5 } else { 8 });
        text(o, v.name.str());
        u32s(o, &[self.shapes[v.shape as usize]]);
        match places {
            [None, Some(p)] if always(parts(p.parts)) => {
                uleb(o, code(p.code).len() as u64);
                o.extend(code(p.code));
            }
            _ if !places.iter().flatten().any(|p| parts(p.parts).iter().any(meets)) => o[at] += 2,
            _ => {
                o[at] += 1;
                u32s(o, &[self.places.len() as u32 + 12]);
                for p in places.iter().flatten() {
                    for r in parts(p.parts).iter().filter(|r| meets(r)) {
                        self.places.push(4);
                        uleb(&mut self.places, r.0 as u64);
                        uleb(&mut self.places, r.1 as u64);
                        uleb(&mut self.places, code(p.code).len() as u64);
                        self.places.extend(code(p.code));
                    }
                }
                self.places.push(0);
            }
        }
    }
}
