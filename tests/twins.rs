//! Writes random programs twice, in Claudium and in Rust, and compares what they print.
//! `fuzz.rs` compares the two backends with each other; here somebody else decides what is
//! right. CLAUDIUM_FUZZ sets the number of programs, CLAUDIUM_SEED where to start.
use std::path::Path;
use std::process::{Command, Output, Stdio};

const EXE: &str = env!("CARGO_BIN_EXE_claudium");

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E3779B97F4A7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58476D1CE4E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D049BB133111EB);
        z ^ (z >> 31)
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
}

/// The same piece of a program in Claudium and in Rust.
#[derive(Clone, Default)]
struct Both {
    c: String,
    r: String,
}
/// Fills named pieces into a text for each language.
macro_rules! both {
    ($c:literal, $r:literal $(, $n:ident = $v:expr)* $(,)?) => {{
        $(let $n = &$v;)*
        Both { c: format!($c, $($n = $n.c),*), r: format!($r, $($n = $n.r),*) }
    }};
}
fn same(s: impl ToString) -> Both {
    Both { c: s.to_string(), r: s.to_string() }
}
fn join(all: &[Both], by: &str) -> Both {
    let of = |f: fn(&Both) -> &str| all.iter().map(f).collect::<Vec<_>>().join(by);
    Both { c: of(|b| &b.c), r: of(|b| &b.r) }
}

#[derive(Clone, PartialEq, Debug)]
enum Ty {
    Int(&'static str),
    F64,
    Bool,
    Str,
    List(Box<Ty>),
    Opt(Box<Ty>),
    Struct(usize),
    Enum(usize),
}
use Ty::*;
const INTS: [&str; 8] = ["i64", "i64", "i32", "i16", "i8", "u64", "u32", "u8"];
const I64: Ty = Int("i64");
impl Ty {
    fn plain(&self) -> bool {
        matches!(self, Int(_) | F64 | Bool)
    }
    fn both(&self) -> Both {
        match self {
            Int(n) => same(n),
            F64 => same("f64"),
            Bool => same("bool"),
            Str => both!("str", "String"),
            List(t) => both!("[{t}]", "Vec<{t}>", t = t.both()),
            Opt(t) => both!("Option<{t}>", "Option<{t}>", t = t.both()),
            Struct(i) => same(format!("S{i}")),
            Enum(i) => same(format!("E{i}")),
        }
    }
    /// The function that writes such a value as text.
    fn show(&self) -> String {
        match self {
            List(t) => format!("list_{}", t.show()),
            Opt(t) => format!("opt_{}", t.show()),
            t => format!("show_{}", t.both().c),
        }
    }
}

#[derive(Clone)]
struct Var {
    name: String,
    ty: Ty,
    changes: bool,
    /// In Rust this is a `&mut`.
    lent: bool,
}
#[derive(Clone, Copy, PartialEq)]
enum How {
    Read,
    Mut,
    Move,
}
struct Fun {
    params: Vec<(How, Ty)>,
    ret: Ty,
    cost: usize,
}
struct Gen {
    r: Rng,
    out: Both,
    vars: Vec<Var>,
    funs: Vec<Fun>,
    structs: Vec<Vec<Ty>>,
    enums: Vec<Vec<Vec<Ty>>>,
    n: usize,
    loops: usize,
    ret: Option<Ty>,
    /// About how many steps the function takes, and how often the current place is reached.
    cost: usize,
    times: usize,
}

const PRELUDE: (&str, &str) = (
    r#"import "std/map"
fn at<T>(xs: [T], i: i64, move other: T) -> T {
    if len(xs) == 0 { return other }
    copy(xs[(i as u64 % len(xs) as u64) as i64])
}
fn each<T, U>(xs: [T], f: fn(T) -> U) -> [U] {
    var out: [U] = []
    for x in xs { push(mut out, f(x)) }
    out
}
fn only<T>(move xs: [T], f: fn(T) -> bool) -> [T] {
    var out: [T] = []
    var rest = xs
    reverse(mut rest)
    while pop(mut rest) is Some(x) { if f(x) { push(mut out, x) } }
    out
}
fn short(move s: str) -> str { if len(s) > 40 { copy(s[..40]) } else { s } }
"#,
    r#"#![allow(warnings)]
use std::collections::BTreeMap;
fn at<T: Clone>(xs: &Vec<T>, i: i64, other: T) -> T {
    if xs.len() == 0 { return other }
    xs[(i as u64 % xs.len() as u64) as usize].clone()
}
fn each<T, U>(xs: &Vec<T>, mut f: impl FnMut(&T) -> U) -> Vec<U> {
    let mut out: Vec<U> = vec![];
    for x in xs { out.push(f(x)) }
    out
}
fn only<T>(xs: Vec<T>, mut f: impl FnMut(&T) -> bool) -> Vec<T> { xs.into_iter().filter(|x| f(x)).collect() }
fn short(s: String) -> String { if s.len() > 40 { s[..40].to_string() } else { s } }
"#,
);

impl Gen {
    fn line(&mut self, b: Both) {
        self.out.c += &b.c;
        self.out.c.push('\n');
        self.out.r += &b.r;
        self.out.r.push('\n');
        self.cost += self.times;
    }
    fn name(&mut self) -> String {
        self.n += 1;
        format!("v{}", self.n)
    }
    fn int(&mut self) -> Ty {
        Int(INTS[self.r.below(INTS.len())])
    }
    /// Any type; `most` keeps the parts of structs and enums from containing themselves.
    fn ty(&mut self, depth: usize) -> Ty {
        match self.r.below(if depth == 0 { 9 } else { 16 }) {
            0..=4 => self.int(),
            5 => F64,
            6 => Bool,
            7 | 8 => Str,
            9 | 10 => List(Box::new(self.ty(depth - 1))),
            11 => Opt(Box::new(self.ty(depth - 1))),
            12 | 13 if !self.structs.is_empty() => Struct(self.r.below(self.structs.len())),
            _ if !self.enums.is_empty() => Enum(self.r.below(self.enums.len())),
            _ => self.int(),
        }
    }
    fn pick_var(&mut self, fits: impl Fn(&Var) -> bool) -> Option<Var> {
        let all: Vec<_> = self.vars.iter().filter(|v| fits(v)).cloned().collect();
        if all.is_empty() { None } else { Some(all[self.r.below(all.len())].clone()) }
    }
    /// A copy of a variable.
    fn read(v: &Var) -> Both {
        let n = same(&v.name);
        if v.ty.plain() { both!("{n}", "{n}.clone()", n = n) } else { both!("copy({n})", "{n}.clone()", n = n) }
    }
    fn literal(&mut self, t: &Ty) -> Both {
        match t {
            Int(n) => {
                let v = match self.r.below(4) {
                    0 => self.r.next() as i64 >> 1,
                    1 => [127, 128, 255, 256, 32767, 65536, 2147483647, 2147483648, 4294967295][self.r.below(9)],
                    _ => self.r.below(12) as i64 - 3,
                };
                let (v, n) = (same(v), same(n));
                both!("({v} as i64 as {n})", "({v}i64 as {n})", v = v, n = n)
            }
            F64 => {
                let v = same(["0.0", "1.0", "-1.5", "0.1", "3.75", "1.0e10", "-1.0e-3", "123456.789", "1.0e300"][self.r.below(9)]);
                both!("({v})", "({v}f64)", v = v)
            }
            Bool => same(self.r.below(2) == 0),
            _ => {
                let s = same(["", "a", "abc", "hello world", "0", "ab", "zz top"][self.r.below(7)]);
                both!("\"{s}\"", "\"{s}\".to_string()", s = s)
            }
        }
    }
    /// A new value of this type.
    fn expr(&mut self, t: &Ty, d: usize) -> Both {
        if self.r.below(5) < 2 {
            if let Some(v) = self.pick_var(|v| v.ty == *t) {
                return Self::read(&v);
            }
        }
        if d > 0 {
            match self.r.below(12) {
                0 => {
                    let (c, a, b) = (self.expr(&Bool, d - 1), self.expr(t, d - 1), self.expr(t, d - 1));
                    return both!("(if {c} {{ {a} }} else {{ {b} }})", "(if {c} {{ {a} }} else {{ {b} }})", c = c, a = a, b = b);
                }
                1 => {
                    if let Some(x) = self.matching(t, d - 1) {
                        return x;
                    }
                }
                2 => {
                    if let Some(v) = self.pick_var(|v| v.ty == List(Box::new(t.clone()))) {
                        let (i, o) = (self.expr(&I64, d - 1), self.expr(t, 0));
                        return both!("at({v}, {i}, {o})", "at(&{v}.clone(), {i}, {o})", v = same(&v.name), i = i, o = o);
                    }
                }
                3 => {
                    if let Some(x) = self.call(Some(t), d - 1) {
                        return x;
                    }
                }
                4 => {
                    let of = self.pick_var(|v| matches!(v.ty, Struct(_)));
                    if let Some(Var { name, ty: Struct(s), .. }) = of {
                        let fits: Vec<_> = (0..self.structs[s].len()).filter(|i| self.structs[s][*i] == *t).collect();
                        if !fits.is_empty() {
                            let f = fits[self.r.below(fits.len())];
                            return Self::read(&Var { name: format!("{name}.f{f}"), ty: t.clone(), changes: false, lent: false });
                        }
                    }
                }
                _ => {}
            }
        }
        match t {
            _ if d == 0 && matches!(t, Int(_) | F64 | Bool | Str) => self.literal(t),
            Int(n) => self.number(n, d),
            F64 => {
                let (a, b) = (self.expr(t, d - 1), self.expr(t, d - 1));
                match self.r.below(7) {
                    0 => both!("({a} / (abs({b}) + 0.001))", "({a} / (({b}).abs() + 0.001))", a = a, b = b),
                    1 => both!("sqrt(abs({a}))", "({a}).abs().sqrt()", a = a),
                    2 => both!("floor({a})", "({a}).floor()", a = a),
                    3 => {
                        let i = self.int();
                        both!("({a} as f64)", "({a} as f64)", a = self.expr(&i, d - 1))
                    }
                    k => {
                        let o = same(["+", "-", "*"][k - 4]);
                        both!("({a} {o} {b})", "({a} {o} {b})", a = a, b = b, o = o)
                    }
                }
            }
            Bool => self.condition(d),
            Str => {
                let (a, b) = (self.expr(t, d - 1), self.expr(t, d - 1));
                let k = self.int();
                match self.r.below(3) {
                    0 => both!("short(\"{{{a}}}{{{b}}}\")", "short(format!(\"{{}}{{}}\", {a}, {b}))", a = a, b = b),
                    1 => both!("short(\"<{{{a}}}|{{{n}}}>\")", "short(format!(\"<{{}}|{{}}>\", {a}, {n}))", a = a, n = self.expr(&k, d - 1)),
                    _ => both!("\"{{{c}}}\"", "format!(\"{{}}\", {c})", c = self.expr(&Bool, d - 1)),
                }
            }
            List(of) => {
                if d > 0 && self.r.below(3) == 0 {
                    return self.mapped(of, d);
                }
                let items: Vec<_> = (0..1 + self.r.below(4)).map(|_| self.expr(of, d.saturating_sub(1))).collect();
                both!("[{i}]", "vec![{i}]", i = join(&items, ", "))
            }
            Opt(of) => {
                let (c, x) = (self.expr(&Bool, d.saturating_sub(1)), self.expr(of, d.saturating_sub(1)));
                both!("(if {c} {{ Some({x}) }} else {{ None }})", "(if {c} {{ Some({x}) }} else {{ None }})", c = c, x = x)
            }
            Struct(s) => {
                let parts: Vec<_> = self.structs[*s].clone().iter().enumerate().map(|(i, t)| {
                    let x = self.expr(t, d.saturating_sub(1));
                    Both { c: format!("f{i}: {}", x.c), r: format!("f{i}: {}", x.r) }
                }).collect();
                both!("{n} {{ {p} }}", "{n} {{ {p} }}", n = t.both(), p = join(&parts, ", "))
            }
            Enum(e) => {
                let v = self.r.below(self.enums[*e].len());
                let parts: Vec<_> = self.enums[*e][v].clone().iter().map(|t| self.expr(t, d.saturating_sub(1))).collect();
                let n = same(format!("E{e}V{v}"));
                if parts.is_empty() { n } else { both!("{n}({p})", "{n}({p})", n = n, p = join(&parts, ", ")) }
            }
        }
    }
    fn number(&mut self, n: &'static str, d: usize) -> Both {
        let t = Int(n);
        let (a, b) = (self.expr(&t, d - 1), self.expr(&t, d - 1));
        let signed = n.starts_with('i');
        match self.r.below(18) {
            0 => both!("({a} / ({b} | 1))", "({a}).wrapping_div({b} | 1)", a = a, b = b),
            1 => both!("({a} % ({b} | 1))", "({a}).wrapping_rem({b} | 1)", a = a, b = b),
            2 => {
                let k = same([2, 3, 7, 8, 100][self.r.below(5)]);
                both!("({a} / {k})", "({a}).wrapping_div({k})", a = a, k = k)
            }
            3 => {
                let k = same([2, 3, 7, 8, 100][self.r.below(5)]);
                both!("({a} % {k})", "({a}).wrapping_rem({k})", a = a, k = k)
            }
            4 => both!("({a} << {b})", "({a}).wrapping_shl({b} as u32)", a = a, b = b),
            5 => both!("({a} >> {b})", "({a}).wrapping_shr({b} as u32)", a = a, b = b),
            6 if signed => both!("(-{a})", "({a}).wrapping_neg()", a = a),
            7 => both!("(!{a})", "(!{a})", a = a),
            8 | 9 => {
                let of = if self.r.below(5) == 0 { F64 } else { self.int() };
                both!("({x} as {n})", "({x} as {n})", x = self.expr(&of, d - 1), n = same(n))
            }
            10 => both!("min({a}, {b})", "({a}).min({b})", a = a, b = b),
            11 => both!("(count_ones({a}) as {n})", "(({a}).count_ones() as {n})", a = a, n = same(n)),
            12 => match self.pick_var(|v| matches!(v.ty, List(_) | Str)) {
                Some(v) => both!("(len({v}) as {n})", "({v}.len() as {n})", v = same(&v.name), n = same(n)),
                None => a,
            },
            13 => both!("({a} & {b})", "({a} & {b})", a = a, b = b),
            14 => both!("({a} ^ {b})", "({a} ^ {b})", a = a, b = b),
            15 => both!("({a} * {b})", "({a}).wrapping_mul({b})", a = a, b = b),
            16 => both!("({a} - {b})", "({a}).wrapping_sub({b})", a = a, b = b),
            _ => both!("({a} + {b})", "({a}).wrapping_add({b})", a = a, b = b),
        }
    }
    fn condition(&mut self, d: usize) -> Both {
        if self.r.below(4) == 0 {
            let o = same(["&&", "||", "==", "!="][self.r.below(4)]);
            return both!("({a} {o} {b})", "({a} {o} {b})", a = self.expr(&Bool, d - 1), b = self.expr(&Bool, d - 1), o = o);
        }
        if self.r.below(6) == 0 {
            if let Some(v) = self.pick_var(|v| matches!(v.ty, Opt(_))) {
                let Opt(of) = &v.ty else { unreachable!() };
                let name = self.name();
                self.vars.push(Var { name: name.clone(), ty: (**of).clone(), changes: false, lent: false });
                let c = self.expr(&Bool, d - 1);
                self.vars.pop();
                return both!("({v} is Some({n}) && {c})", "(match &{v}.clone() {{ Some({n}) => {c}, None => false }})", v = same(&v.name), n = same(name), c = c);
            }
        }
        let t = self.ty(1);
        let (a, b) = (self.expr(&t, d - 1), self.expr(&t, d - 1));
        let o = same(if matches!(t, Int(_) | F64 | Str) { ["==", "!=", "<", "<=", ">", ">="][self.r.below(6)] } else { ["==", "!="][self.r.below(2)] });
        both!("({a} {o} {b})", "(({a}) {o} ({b}))", a = a, b = b, o = o)
    }
    /// A `match` on an enum or an Option that is in a variable.
    fn matching(&mut self, t: &Ty, d: usize) -> Option<Both> {
        let v = self.pick_var(|v| matches!(v.ty, Enum(_) | Opt(_)))?;
        let arms = match &v.ty {
            Enum(e) => self.enums[*e].clone().into_iter().enumerate().map(|(i, p)| (format!("E{e}V{i}"), p)).collect(),
            Opt(of) => vec![("Some".to_string(), vec![(**of).clone()]), ("None".to_string(), vec![])],
            _ => unreachable!(),
        };
        let before = self.vars.len();
        let mut done = vec![];
        let last = arms.len() - 1;
        for (i, (name, parts)) in arms.into_iter().enumerate() {
            let names: Vec<_> = parts.iter().map(|_| self.name()).collect();
            self.vars.extend(names.iter().zip(&parts).map(|(n, t)| Var { name: n.clone(), ty: t.clone(), changes: false, lent: false }));
            let pat = if i == last && self.r.below(3) == 0 { "_".into() } else if names.is_empty() { name } else { format!("{name}({})", names.join(", ")) };
            if pat == "_" {
                self.vars.truncate(before);
            }
            let x = self.expr(t, d);
            done.push(both!("{p} => {x}", "{p} => {x}", p = same(pat), x = x));
            self.vars.truncate(before);
        }
        Some(both!("(match {v} {{ {a} }})", "(match &{v}.clone() {{ {a} }})", v = same(&v.name), a = join(&done, ", ")))
    }
    /// A list made from another one, by a closure that may use what is around it.
    fn mapped(&mut self, of: &Ty, d: usize) -> Both {
        let from = self.ty(0);
        let list = self.expr(&List(Box::new(from.clone())), 1);
        let name = self.name();
        self.vars.push(Var { name: name.clone(), ty: from.clone(), changes: false, lent: false });
        self.times *= 20;
        let whole = from == *of && self.r.below(2) == 0;
        let x = self.expr(if whole { &Bool } else { of }, d - 1);
        self.times /= 20;
        self.vars.pop();
        let (n, t) = (same(name), from.both());
        if whole {
            both!("only({l}, fn({n}: {t}) {{ {x} }})", "only({l}, |{n}: &{t}| {{ {x} }})", l = list, n = n, t = t, x = x)
        } else {
            both!("each({l}, fn({n}: {t}) {{ {x} }})", "each(&{l}, |{n}: &{t}| {{ {x} }})", l = list, n = n, t = t, x = x)
        }
    }
    /// A call of a function made earlier: one that gives `t` and changes nothing, or any
    /// one as a statement. For the second, everything else is worked out before.
    fn call(&mut self, t: Option<&Ty>, d: usize) -> Option<Both> {
        let fits: Vec<usize> = (0..self.funs.len()).filter(|i| {
            let f = &self.funs[*i];
            t.is_none_or(|t| f.ret == *t && f.params.iter().all(|p| p.0 != How::Mut)) && self.times * f.cost < 30_000
        }).collect();
        if fits.is_empty() {
            return None;
        }
        let i = fits[self.r.below(fits.len())];
        self.cost += self.times * self.funs[i].cost;
        let mut used: Vec<String> = vec![];
        let mut args = vec![];
        for (how, ty) in self.funs[i].params.clone() {
            if how == How::Mut {
                let v = self.pick_var(|v| v.ty == ty && v.changes && !used.contains(&v.name))?;
                let star = Both { c: String::new(), r: if v.lent { "*".into() } else { String::new() } };
                args.push(both!("mut {s}{n}", "&mut {s}{n}", s = star, n = same(&v.name)));
                used.push(v.name);
                continue;
            }
            let mut x = self.expr(&ty, d);
            if t.is_none() {
                let n = same(self.name());
                self.line(both!("let {n}: {t} = {x}", "let {n}: {t} = {x};", n = n, t = ty.both(), x = x));
                x = n;
            }
            args.push(if how == How::Move || ty.plain() { x } else { both!("{x}", "&{x}", x = x) });
        }
        Some(both!("{f}({a})", "{f}({a})", f = same(format!("f{i}")), a = join(&args, ", ")))
    }

    fn block(&mut self, count: usize, depth: usize) {
        let before = self.vars.len();
        for _ in 0..count {
            self.statement(depth, before);
        }
        self.vars.truncate(before);
    }
    fn declare(&mut self, t: Ty, x: Both) {
        let n = self.name();
        let changes = self.r.below(4) > 0;
        let (s, ty) = (same(&n), t.both());
        self.line(if changes { both!("var {n}: {t} = {x}", "let mut {n}: {t} = {x};", n = s, t = ty, x = x) } else { both!("let {n}: {t} = {x}", "let {n}: {t} = {x};", n = s, t = ty, x = x) });
        self.vars.push(Var { name: n, ty: t, changes, lent: false });
    }
    fn statement(&mut self, depth: usize, base: usize) {
        match self.r.below(20) {
            0..=4 => {
                let t = self.ty(2);
                let x = if matches!(t, List(_)) && self.r.below(4) == 0 { both!("[]", "vec![]") } else { self.expr(&t, 3) };
                self.declare(t, x);
            }
            5 => {
                // The value moves on, and its old name is gone.
                let own = self.vars[base..].iter().position(|v| !v.lent);
                if let Some(i) = own.filter(|_| self.r.below(2) == 0) {
                    let v = self.vars.remove(base + i);
                    self.declare(v.ty, same(v.name));
                }
            }
            6..=9 => {
                let Some(v) = self.pick_var(|v| v.changes) else { return };
                let star = Both { c: String::new(), r: if v.lent { "*".into() } else { String::new() } };
                let n = same(&v.name);
                match (&v.ty, self.r.below(3)) {
                    (Struct(s), 0 | 1) => {
                        let f = self.r.below(self.structs[*s].len());
                        let x = self.expr(&self.structs[*s][f].clone(), 2);
                        self.line(both!("{n}.{f} = {x}", "{n}.{f} = {x};", n = n, f = same(format!("f{f}")), x = x));
                    }
                    (Int(_), 0 | 1) => {
                        let x = self.expr(&v.ty, 3);
                        let k = self.r.below(3);
                        let (o, w) = ([("+=", "add"), ("-=", "sub"), ("*=", "mul")][k].0, ["add", "sub", "mul"][k]);
                        let o = Both { c: o.into(), r: w.into() };
                        self.line(both!("{s}{n} {o} {x}", "{s}{n} = {n}.wrapping_{o}({x});", n = n, o = o, x = x, s = star));
                    }
                    (List(of), k) if k < 2 || self.r.below(2) == 0 => self.change_list(&v, of),
                    _ => {
                        let x = self.expr(&v.ty, 3);
                        self.line(both!("{s}{n} = {x}", "{s}{n} = {x};", s = star, n = n, x = x));
                    }
                }
            }
            10 if depth > 0 => {
                // Compared, or `if x is Some(n)` would hold `x` until the end of the block.
                let c = self.expr(&Bool, 2);
                self.line(both!("if {c} == true {{", "if {c} == true {{", c = c));
                self.block(3, depth - 1);
                self.line(same("} else {"));
                self.block(2, depth - 1);
                self.line(same("}"));
            }
            11 | 12 if depth > 0 => {
                let (n, k) = (self.name(), self.r.below(7));
                self.line(both!("for {n} in 0..{k} {{", "for {n} in 0i64..{k} {{", n = same(&n), k = same(k)));
                self.vars.push(Var { name: n, ty: I64, changes: false, lent: false });
                self.round(7, depth);
                self.vars.pop();
            }
            13 if depth > 0 => self.over_list(depth),
            14 if depth > 0 => {
                // Counts, so that it ends.
                let (n, c) = (self.name(), self.expr(&Bool, 2));
                self.line(both!("var {n} = 0\nwhile {n} < 5 && {c} == true {{\n{n} += 1", "let mut {n} = 0i64;\nwhile {n} < 5 && {c} == true {{\n{n} += 1;", n = same(&n), c = c));
                self.vars.push(Var { name: n, ty: I64, changes: false, lent: false });
                self.round(5, depth);
            }
            15 if self.ret.is_some() && depth < 2 => {
                let (c, x) = (self.expr(&Bool, 2), self.expr(&self.ret.clone().unwrap(), 2));
                self.line(both!("if {c} {{ return {x} }}", "if {c} {{ return {x}; }}", c = c, x = x));
            }
            16 => {
                if let Some(x) = self.call(None, 2) {
                    self.line(both!("_ = {x}", "let _ = {x};", x = x));
                }
            }
            17 => self.a_map(),
            18 => self.counting(),
            _ => {
                let Some(v) = self.pick_var(|_| true) else { return };
                self.show(&v);
            }
        }
    }
    fn round(&mut self, times: usize, depth: usize) {
        self.loops += 1;
        self.times *= times;
        self.block(3, depth - 1);
        if self.r.below(3) == 0 {
            let w = same(["break", "continue"][self.r.below(2)]);
            let c = self.expr(&Bool, 1);
            self.line(both!("if {c} {{ {w} }}", "if {c} {{ {w}; }}", c = c, w = w));
            // Something after it that may be left out.
            self.block(1, 0);
        }
        self.times /= times;
        self.loops -= 1;
        self.line(same("}"));
    }
    fn over_list(&mut self, depth: usize) {
        let mutable = self.r.below(2) == 0;
        let Some(v) = self.pick_var(|v| matches!(v.ty, List(_)) && (v.changes || !mutable)) else { return };
        let List(of) = v.ty.clone() else { unreachable!() };
        // Nothing else may touch the list meanwhile.
        let i = self.vars.iter().position(|w| w.name == v.name).unwrap();
        let hidden = self.vars.remove(i);
        let n = self.name();
        let (l, x) = (same(&v.name), same(&n));
        self.line(if mutable { both!("for mut {x} in {l} {{", "for {x} in {l}.iter_mut() {{", x = x, l = l) } else { both!("for {x} in {l} {{", "for {x} in {l}.iter() {{", x = x, l = l) });
        self.vars.push(Var { name: n, ty: *of, changes: mutable, lent: mutable });
        self.round(20, depth);
        self.vars.pop();
        self.vars.insert(i, hidden);
    }
    fn change_list(&mut self, v: &Var, of: &Ty) {
        let (n, x, i) = (same(&v.name), self.expr(of, 2), self.expr(&I64, 1));
        let k = same(self.name());
        let b = match self.r.below(10) {
            0..=2 => both!("if len({n}) < 20 {{ push(mut {n}, {x}) }}", "if {n}.len() < 20 {{ let x = {x}; {n}.push(x); }}", n = n, x = x),
            3 => both!("_ = pop(mut {n})", "{n}.pop();", n = n),
            4 => both!("if len({n}) > 0 {{ let {k} = ({i} as u64 % len({n}) as u64) as i64; {n}[{k}] = {x} }}", "if {n}.len() > 0 {{ let {k} = ({i} as u64 % {n}.len() as u64) as usize; let x = {x}; {n}[{k}] = x; }}", n = n, k = k, i = i, x = x),
            5 => both!("if len({n}) > 0 && len({n}) < 20 {{ let {k} = ({i} as u64 % len({n}) as u64) as i64; insert(mut {n}, {k}, {x}) }}", "if {n}.len() > 0 && {n}.len() < 20 {{ let {k} = ({i} as u64 % {n}.len() as u64) as usize; let x = {x}; {n}.insert({k}, x); }}", n = n, k = k, i = i, x = x),
            6 => both!("if len({n}) > 0 {{ let {k} = ({i} as u64 % len({n}) as u64) as i64; _ = remove(mut {n}, {k}) }}", "if {n}.len() > 0 {{ let {k} = ({i} as u64 % {n}.len() as u64) as usize; {n}.remove({k}); }}", n = n, k = k, i = i),
            7 => both!("reverse(mut {n})", "{n}.reverse();", n = n),
            8 if matches!(of, Int(_) | Str) => both!("sort(mut {n})", "{n}.sort();", n = n),
            8 => both!("truncate(mut {n}, 3)", "{n}.truncate(3);", n = n),
            _ => {
                let more = self.expr(&v.ty, 1);
                let t = v.ty.both();
                both!("let {k}: {t} = {m}\nextend(mut {n}, {k})\ntruncate(mut {n}, 20)", "let mut {k}: {t} = {m};\n{n}.append(&mut {k});\n{n}.truncate(20);", k = k, t = t, m = more, n = n)
            }
        };
        self.line(b);
    }
    /// A map that is filled, partly emptied, and asked.
    fn a_map(&mut self) {
        let key = if self.r.below(3) == 0 { Str } else { self.int() };
        let val = self.ty(1);
        let (m, i) = (same(self.name()), self.name());
        self.line(both!("var {m}: Map<{k}, {v}> = new_map()", "let mut {m}: BTreeMap<{k}, {v}> = BTreeMap::new();", m = m, k = key.both(), v = val.both()));
        let to = self.r.below(12);
        self.line(both!("for {i} in 0..{to} {{", "for {i} in 0i64..{to} {{", i = same(&i), to = same(to)));
        self.vars.push(Var { name: i, ty: I64, changes: false, lent: false });
        self.times *= 12;
        for _ in 0..3 {
            let (k, v) = (self.expr(&key, 2), self.expr(&val, 1));
            let b = if self.r.below(3) == 0 { both!("_ = delete(mut {m}, {k})", "{m}.remove(&{k});", m = m, k = k) } else { both!("set(mut {m}, {k}, {v})", "{m}.insert({k}, {v});", m = m, k = k, v = v) };
            self.line(b);
        }
        self.times /= 12;
        self.vars.pop();
        self.line(same("}"));
        let k = self.expr(&key, 2);
        let t = Opt(Box::new(val));
        self.line(both!("print(\"{{len({m}.keys)}}\")", "println!(\"{{}}\", {m}.len());", m = m));
        self.declare(t, both!("get({m}, {k})", "{m}.get(&{k}).cloned()", m = m, k = k));
    }
    /// A closure that changes something outside of it.
    fn counting(&mut self) {
        let Some(v) = self.pick_var(|v| matches!(v.ty, List(_))) else { return };
        let List(of) = &v.ty else { unreachable!() };
        let (sum, x) = (self.name(), self.name());
        self.vars.push(Var { name: x.clone(), ty: (**of).clone(), changes: false, lent: false });
        self.times *= 20;
        let (a, b) = (self.expr(&I64, 2), self.expr(&Bool, 1));
        self.times /= 20;
        self.vars.pop();
        self.line(both!(
            "var {s} = 0\nlet {s}n = len(each({v}, fn({x}: {t}) {{ {s} += {a}; {b} }}))\n{s} += {s}n",
            "let mut {s} = 0i64;\nlet {s}n = each(&{v}.clone(), |{x}: &{t}| {{ {s} = {s}.wrapping_add({a}); {b} }}).len() as i64;\n{s} = {s}.wrapping_add({s}n);",
            s = same(&sum), v = same(&v.name), x = same(x), t = of.both(), a = a, b = b
        ));
        self.vars.push(Var { name: sum, ty: I64, changes: true, lent: false });
    }
    fn show(&mut self, v: &Var) {
        let (f, n) = (same(v.ty.show()), same(&v.name));
        self.line(if v.ty.plain() { both!("print({f}({n}))", "println!(\"{{}}\", {f}({n}.clone()));", f = f, n = n) } else { both!("print({f}({n}))", "println!(\"{{}}\", {f}(&{n}.clone()));", f = f, n = n) });
    }

    /// Functions that write each type as text, the same way in both languages.
    fn shows(&mut self) {
        let mut all: Vec<Ty> = INTS[1..].iter().map(|n| Int(n)).chain([F64, Bool, Str]).collect();
        all.extend((0..self.structs.len()).map(Struct));
        all.extend((0..self.enums.len()).map(Enum));
        for _ in 0..2 {
            for t in all.clone() {
                for t in [List(Box::new(t.clone())), Opt(Box::new(t))] {
                    if !all.contains(&t) {
                        all.push(t);
                    }
                }
            }
        }
        let part = |t: &Ty, n: &str| {
            let (f, n) = (same(t.show()), same(n));
            if t.plain() { both!("{{{f}({n})}}", "{f}({n}.clone())", f = f, n = n) } else { both!("{{{f}({n})}}", "{f}(&{n}.clone())", f = f, n = n) }
        };
        let text = |name: &str, parts: &[Both]| Both {
            c: format!("\"{name}({})\"", parts.iter().map(|p| p.c.as_str()).collect::<Vec<_>>().join(",")),
            r: format!("format!(\"{name}({})\"{})", vec!["{}"; parts.len()].join(","), parts.iter().map(|p| format!(", {}", p.r)).collect::<String>()),
        };
        for t in all {
            let body = match &t {
                F64 => both!("\"{{x as i64}} {{x * 8.0 < 1.0}}\"", "format!(\"{{}} {{}}\", x as i64, x * 8.0 < 1.0)"),
                Int(_) | Bool => both!("\"{{x}}\"", "format!(\"{{}}\", x)"),
                Str => both!("\"'{{x}}'\"", "format!(\"'{{}}'\", x)"),
                List(of) => both!("var s = \"[\"\nfor y in x {{ s += \"{p};\" }}\ns += \"]\"\ns", "let mut s = \"[\".to_string();\nfor y in x {{ s += &format!(\"{{}};\", {p}); }}\ns += \"]\";\ns", p = part(of, "y")),
                Opt(of) => both!("match x {{ Some(y) => \"some {p}\", None => \"none\" }}", "match x {{ Some(y) => format!(\"some {{}}\", {p}), None => \"none\".to_string() }}", p = part(of, "y")),
                Struct(s) => text(&format!("S{s}"), &self.structs[*s].iter().enumerate().map(|(i, t)| part(t, &format!("x.f{i}"))).collect::<Vec<_>>()),
                Enum(e) => {
                    let arms: Vec<_> = self.enums[*e].iter().enumerate().map(|(i, p)| {
                        let names: Vec<_> = (0..p.len()).map(|k| format!("p{k}")).collect();
                        let pat = if p.is_empty() { format!("E{e}V{i}") } else { format!("E{e}V{i}({})", names.join(", ")) };
                        let parts: Vec<_> = p.iter().zip(&names).map(|(t, n)| part(t, n)).collect();
                        both!("{p} => {t}", "{p} => {t}", p = same(pat), t = text(&format!("V{i}"), &parts))
                    }).collect();
                    both!("match x {{ {a} }}", "match x {{ {a} }}", a = join(&arms, ", "))
                }
            };
            let by = Both { c: String::new(), r: if t.plain() { String::new() } else { "&".into() } };
            self.line(both!("fn {f}(x: {b}{t}) -> str {{\n{x}\n}}", "fn {f}(x: {b}{t}) -> String {{\n{x}\n}}", f = same(t.show()), t = t.both(), x = body, b = by));
        }
    }

    fn program(seed: u64) -> Both {
        let mut g = Gen { r: Rng(seed), out: Both { c: PRELUDE.0.into(), r: PRELUDE.1.into() }, vars: vec![], funs: vec![], structs: vec![], enums: vec![], n: 0, loops: 0, ret: None, cost: 0, times: 1 };
        for i in 0..2 {
            let parts: Vec<_> = (0..1 + g.r.below(4)).map(|_| g.ty(1)).collect();
            let fields: Vec<_> = parts.iter().enumerate().map(|(k, t)| both!("{n}: {t}", "{n}: {t}", n = same(format!("f{k}")), t = t.both())).collect();
            g.line(both!("struct {n} {{ {f} }}", "#[derive(Clone, PartialEq)]\nstruct {n} {{ {f} }}", n = same(format!("S{i}")), f = join(&fields, ", ")));
            g.structs.push(parts);
            let all: Vec<Vec<Ty>> = (0..2 + g.r.below(3)).map(|_| (0..g.r.below(4)).map(|_| g.ty(1)).collect()).collect();
            let vs: Vec<_> = all.iter().enumerate().map(|(k, p)| {
                let n = same(format!("E{i}V{k}"));
                let p: Vec<_> = p.iter().map(Ty::both).collect();
                if p.is_empty() { n } else { both!("{n}({p})", "{n}({p})", n = n, p = join(&p, ", ")) }
            }).collect();
            g.line(both!("enum {n} {{ {v} }}", "#[derive(Clone, PartialEq)]\nenum {n} {{ {v} }}\nuse {n}::*;", n = same(format!("E{i}")), v = join(&vs, ", ")));
            g.enums.push(all);
        }
        g.shows();
        for i in 0..4 {
            let params: Vec<_> = (0..g.r.below(9)).map(|_| {
                let how = [How::Read, How::Read, How::Mut, How::Move][g.r.below(4)];
                (how, g.ty(2))
            }).collect();
            let ret = g.ty(1);
            let mut ps = vec![];
            for (how, t) in &params {
                let n = g.name();
                let (s, ty) = (same(&n), t.both());
                ps.push(match how {
                    How::Mut => both!("mut {n}: {t}", "{n}: &mut {t}", n = s, t = ty),
                    How::Move if !t.plain() => both!("move {n}: {t}", "{n}: {t}", n = s, t = ty),
                    _ if t.plain() => both!("{n}: {t}", "{n}: {t}", n = s, t = ty),
                    _ => both!("{n}: {t}", "{n}: &{t}", n = s, t = ty),
                });
                g.vars.push(Var { name: n, ty: t.clone(), changes: *how == How::Mut, lent: *how == How::Mut });
            }
            (g.cost, g.times) = (1, 1);
            g.line(both!("fn {f}({p}) -> {t} {{", "fn {f}({p}) -> {t} {{", f = same(format!("f{i}")), p = join(&ps, ", "), t = ret.both()));
            g.ret = Some(ret.clone());
            g.block(6, 2);
            let x = g.expr(&ret, 2);
            g.line(both!("{x}\n}}", "{x}\n}}", x = x));
            g.vars.clear();
            let params = params.into_iter().map(|(h, t)| if h == How::Move && t.plain() { (How::Read, t) } else { (h, t) }).collect();
            g.funs.push(Fun { params, ret, cost: g.cost });
        }
        g.ret = None;
        g.times = 1;
        g.line(same("fn main() {"));
        for _ in 0..14 {
            g.statement(2, 0);
        }
        for v in g.vars.clone() {
            g.show(&v);
        }
        g.line(same("}"));
        g.out
    }
}
fn number(name: &str, usual: u64) -> u64 {
    std::env::var(name).ok().and_then(|v| v.parse().ok()).unwrap_or(usual)
}
fn run(c: &mut Command) -> Output {
    c.stdin(Stdio::null()).output().unwrap()
}

#[test]
fn rust_agrees() {
    let dir = std::env::temp_dir().join(format!("claudium-twins-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let (base, n) = (number("CLAUDIUM_SEED", 0), number("CLAUDIUM_FUZZ", 40));
    let next = std::sync::atomic::AtomicU64::new(0);
    let one = |seed: u64, dir: &Path| {
        let p = Gen::program(seed);
        let at = |end: &str| dir.join(format!("{seed}{end}"));
        std::fs::write(at(".cld"), &p.c).unwrap();
        std::fs::write(at(".rs"), &p.r).unwrap();
        let text = |o: &Output| format!("exit {:?}\n{}{}", o.status.code(), String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
        let fail = |what: &str, a: &Output, b: &Output| {
            let keep = |end: &str| {
                let to = std::env::temp_dir().join(format!("claudium-twin-{seed}{end}"));
                std::fs::copy(at(end), &to).unwrap();
                to.display().to_string()
            };
            panic!("seed {seed}, {what}: {} and {}\n--- Rust\n{:.3000}\n--- Claudium\n{:.3000}", keep(".cld"), keep(".rs"), text(a), text(b));
        };
        let built = run(Command::new(std::env::var("RUSTC").unwrap_or("rustc".into())).args(["--edition", "2021", "-Cdebuginfo=0", "-Coverflow-checks=off", "-Awarnings", "-o"]).arg(at(".exe")).arg(at(".rs")));
        if !built.status.success() {
            fail("Rust does not take it", &built, &built);
        }
        let want = run(Command::new("timeout").arg("20").arg(at(".exe")));
        for how in [&["run", "--check-memory"][..], &["run", "--check-memory", "--release"]] {
            let got = run(Command::new("timeout").arg("30").arg(EXE).args(how).arg(at(".cld")));
            if got.stdout != want.stdout || got.status.code() != Some(0) || want.status.code() != Some(0) {
                fail(how.last().unwrap(), &want, &got);
            }
        }
        for end in [".cld", ".rs", ".exe"] {
            std::fs::remove_file(at(end)).unwrap();
        }
    };
    std::thread::scope(|s| {
        for _ in 0..std::thread::available_parallelism().map_or(1, |n| n.get()) {
            s.spawn(|| loop {
                let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                if i >= n {
                    break;
                }
                one(base + i, &dir);
            });
        }
    });
    std::fs::remove_dir_all(&dir).unwrap();
}
