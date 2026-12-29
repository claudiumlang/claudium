//! Random tests. Random valid programs must behave the same in both build
//! modes, and damaged source text must give an error message, never a crash.
//! More rounds: CLAUDIUM_FUZZ=2000 cargo test --release --test fuzz
use std::fmt::Write;
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};

const EXE: &str = env!("CARGO_BIN_EXE_claudium");
const INTS: [(&str, u32, bool); 8] = [("i8", 8, true), ("i16", 16, true), ("i32", 32, true), ("i64", 64, true), ("u8", 8, false), ("u16", 16, false), ("u32", 32, false), ("u64", 64, false)];

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E3779B97F4A7C15);
        let z = (self.0 ^ self.0 >> 30).wrapping_mul(0xBF58476D1CE4E5B9);
        let z = (z ^ z >> 27).wrapping_mul(0x94D049BB133111EB);
        z ^ z >> 31
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
    fn pick<'a, T>(&mut self, xs: &'a [T]) -> &'a T {
        &xs[self.below(xs.len())]
    }
}

/// Writes one program. Variables are (name, type, can change).
struct Gen {
    r: Rng,
    out: String,
    vars: Vec<(String, &'static str, bool)>,
    fns: Vec<(String, Vec<&'static str>, &'static str)>,
    n: usize,
    loops: usize,
    ret: Option<&'static str>,
}
fn bits(t: &str) -> Option<(u32, bool)> {
    INTS.iter().find(|i| i.0 == t).map(|i| (i.1, i.2))
}
impl Gen {
    fn ty(&mut self) -> &'static str {
        match self.r.below(14) {
            0..=4 => "i64",
            5 | 6 => "f64",
            7 => "f32",
            8 => "bool",
            _ => self.r.pick(&INTS).0,
        }
    }
    fn literal(&mut self, t: &str) -> String {
        if t == "bool" {
            return ["true", "false"][self.r.below(2)].into();
        }
        if t.starts_with('f') {
            let v = ["0.0", "1.0", "-1.5", "0.1", "3.75", "1e10", "-1e-3", "123456.789", "1e30"];
            return format!("({} as {t})", self.r.pick(&v));
        }
        let (n, signed) = bits(t).unwrap();
        let raw = match self.r.below(5) {
            0 => self.r.next(),
            1 => 1u64 << self.r.below(n as usize),
            2 => (1u64 << self.r.below(n as usize)).wrapping_sub(1),
            _ => self.r.below(20) as u64,
        };
        if signed {
            let v = (raw as i64) << (64 - n) >> (64 - n);
            format!("({v} as {t})")
        } else {
            format!("({} as {t})", raw << (64 - n) >> (64 - n))
        }
    }
    fn expr(&mut self, t: &'static str, depth: usize) -> String {
        let known: Vec<String> = self.vars.iter().filter(|v| v.1 == t).map(|v| v.0.clone()).collect();
        if depth == 0 || self.r.below(6) == 0 {
            return if known.is_empty() || self.r.below(4) == 0 { self.literal(t) } else { self.r.pick(&known).clone() };
        }
        let d = depth - 1;
        match self.r.below(12) {
            0 => {
                let f: Vec<_> = self.fns.iter().filter(|f| f.2 == t).cloned().collect();
                if !f.is_empty() && self.loops == 0 {
                    let (name, ps, _) = self.r.pick(&f).clone();
                    let args: Vec<String> = ps.iter().map(|p| self.expr(p, d.min(1))).collect();
                    return format!("{name}({})", args.join(", "));
                }
            }
            1 => return format!("if {} {{ {} }} else {{ {} }}", self.expr("bool", d), self.expr(t, d), self.expr(t, d)).replacen("if", "(if", 1) + ")",
            2 | 3 if t != "bool" => {
                let from = self.ty();
                if from != "bool" {
                    return format!("({} as {t})", self.expr(from, d));
                }
            }
            4 if t == "i64" => return format!("table[({}) & 7]", self.expr("i64", d)),
            _ => {}
        }
        let (a, b) = (self.expr(t, d), self.expr(t, d));
        if t == "bool" {
            if self.r.below(4) == 0 {
                return format!("({a} {} {b})", self.r.pick(&["&&", "||", "==", "!="]));
            }
            let of = self.ty();
            if of == "bool" {
                return format!("!{a}");
            }
            let (a, b) = (self.expr(of, d), self.expr(of, d));
            return format!("({a} {} {b})", self.r.pick(&["<", "<=", ">", ">=", "==", "!="]));
        }
        if t.starts_with('f') {
            return match self.r.below(9) {
                0 => format!("sqrt({a})"),
                1 => format!("floor({a})"),
                2 => format!("abs({a})"),
                3 => format!("min({a}, {b})"),
                4 => format!("round({a})"),
                5 => format!("({a} / {b})"),
                6 => format!("({a} / {b} * {a})"),
                _ => format!("({a} {} {b})", self.r.pick(&["+", "-", "*"])),
            };
        }
        let (n, signed) = bits(t).unwrap();
        match self.r.below(14) {
            0 => format!("({a} / ({b} | 1))"),
            1 => format!("({a} % ({b} | 1))"),
            2 => format!("({a} / {})", self.r.pick(&["2", "3", "8", "7", "100"])),
            3 => format!("({a} % {})", self.r.pick(&["2", "3", "8", "7", "100"])),
            4 => format!("({a} << {})", self.r.below(n as usize + 3)),
            5 => format!("({a} >> {b})"),
            6 if signed => format!("(-{a})"),
            7 => format!("(!{a})"),
            _ => format!("({a} {} {b})", self.r.pick(&["+", "-", "*", "&", "|", "^"])),
        }
    }
    fn name(&mut self) -> String {
        self.n += 1;
        format!("v{}", self.n)
    }
    fn line(&mut self, s: &str) {
        self.out.push_str(s);
        self.out.push('\n');
    }
    fn block(&mut self, count: usize, depth: usize) {
        let vars = self.vars.len();
        for _ in 0..count {
            match self.r.below(12) {
                0..=3 => {
                    let (t, n) = (self.ty(), self.name());
                    let e = self.expr(t, 3);
                    self.line(&format!("var {n}: {t} = {e}"));
                    self.vars.push((n, t, true));
                }
                4..=6 => {
                    let can: Vec<_> = self.vars.iter().filter(|v| v.2).cloned().collect();
                    if !can.is_empty() {
                        let (n, t, _) = self.r.pick(&can).clone();
                        let e = self.expr(t, 3);
                        let op = if t == "bool" { "=" } else { *self.r.pick(&["=", "+=", "-=", "*="]) };
                        self.line(&format!("{n} {op} {e}"));
                    }
                }
                7 if depth > 0 => {
                    let c = self.expr("bool", 2);
                    self.line(&format!("if {c} {{"));
                    self.block(3, depth - 1);
                    self.line("} else {");
                    self.block(2, depth - 1);
                    self.line("}");
                }
                8 if depth > 0 => {
                    let (n, k) = (self.name(), self.r.below(12));
                    let (to, by) = (self.r.pick(&["..", "..="]).to_string(), 1 + self.r.below(4));
                    let head = match self.r.below(4) {
                        0 => format!("for {n} in 0{to}{k} by {by} {{"),
                        1 => format!("for {n} in {k}{to}0 by -{by} {{"),
                        2 => format!("for {n} in 0{to}{k} {{"),
                        _ => format!("for {n} in 0..{k} {{"),
                    };
                    self.line(&head);
                    self.vars.push((n, "i64", false));
                    self.loops += 1;
                    self.block(4, depth - 1);
                    if self.r.below(3) == 0 {
                        let c = self.expr("bool", 1);
                        let what = ["break", "continue"][self.r.below(2)];
                        self.line(&format!("if {c} {{ {what} }}"));
                    }
                    self.loops -= 1;
                    self.vars.pop();
                    self.line("}");
                }
                9 if self.r.below(2) == 0 => self.pick_arm(depth),
                9 => {
                    let (i, e) = (self.expr("i64", 1), self.expr("i64", 2));
                    self.line(&format!("table[({i}) & 7] = {e}"));
                }
                10 if self.ret.is_some() && depth < 2 => {
                    let (c, e) = (self.expr("bool", 1), self.expr(self.ret.unwrap(), 2));
                    self.line(&format!("if {c} {{ return {e} }}"));
                }
                _ => {
                    let t = self.ty();
                    let e = self.expr(t, 2);
                    let n = self.name();
                    self.line(&format!("let {n} = {e}"));
                    self.line(&format!("text = \"{{len(text)}} {{{n}}}\""));
                }
            }
        }
        self.vars.truncate(vars);
    }
    /// A `match` on a number, alone or in a tuple with an Option, or an `is`.
    fn pick_arm(&mut self, depth: usize) {
        let t = self.r.pick(&INTS).0;
        let (x, y, n) = (self.expr(t, 2), self.expr("i64", 1), self.name());
        let c = self.expr("bool", 1);
        let (a, b) = (self.r.below(60), self.r.below(60));
        let (a, b) = (a.min(b), a.max(b));
        let to = format!("v{} = ", self.n + 1);
        let kept = self.name();
        self.line(&format!("var {kept} = 0"));
        let line = match self.r.below(3) {
            0 => format!("match {x} {{ {a}..={b} => {to}1, {n} if {c} => {to}{n} as i64, 100 | 101..120 => {to}2, _ => {to}3 }}"),
            1 => format!(
                "match ({x}, if {c} {{ Some((\"t{{len(text)}}\", {y})) }} else {{ None }}) {{ ({a}..={b}, None) => {to}1, (_, Some((s, 0..=50))) => {to}len(s), ({n}, Some((s, w))) if w < 0 => {to}w + len(s) + {n} as i64, (_, Some(_)) => {to}4, (_, None) => {to}5 }}"
            ),
            _ => format!("if (if {c} {{ Some(\"{{len(text)}}\") }} else {{ None }}) is Some(s) && {y} is {a}..={b} {{ {to}len(s) }}"),
        };
        self.line(&line);
        self.vars.push((kept, "i64", true));
        if depth > 0 && self.r.below(2) == 0 {
            self.line(&format!("text = \"{{len(text):3}}{{{x}:>7}}\""));
        }
    }
    fn program(seed: u64) -> String {
        let mut g = Gen { r: Rng(seed), out: String::new(), vars: vec![], fns: vec![], n: 0, loops: 0, ret: None };
        for i in 0..4 {
            let ps: Vec<&'static str> = (0..g.r.below(11)).map(|_| g.ty()).collect();
            let ret = g.ty();
            let mut head = format!("fn f{i}(");
            for (k, p) in ps.iter().enumerate() {
                let _ = write!(head, "p{k}: {p}, ");
                g.vars.push((format!("p{k}"), p, false));
            }
            g.line(&format!("{head}) -> {ret} {{\nvar table = [3, -1, 7, 100, 0, 5, -9, 1]\nvar text = \"\""));
            g.ret = Some(ret);
            g.block(6, 2);
            let e = g.expr(ret, 3);
            // Every other program also works out its results while compiling,
            // where nothing can be printed.
            let odd = if seed % 2 == 0 { "if len(text) == 1 { print(text) }\n" } else { "" };
            g.line(&format!("{odd}{e}\n}}"));
            g.vars.clear();
            g.fns.push((format!("f{i}"), ps, ret));
        }
        g.ret = None;
        g.line("fn main() {\nvar table = [1, 2, 3, 4, 5, 6, 7, 8]\nvar text = \"\"");
        g.block(8, 2);
        let mut consts: Vec<String> = vec![];
        for i in 0..4 {
            for _ in 0..3 {
                let args: Vec<String> = g.fns[i].1.clone().iter().map(|p| g.literal(p)).collect();
                let call = format!("f{i}({})", args.join(", "));
                g.line(&format!("print({call})"));
                if seed % 2 == 1 {
                    let (k, t) = (consts.len(), g.fns[i].2);
                    consts.push(format!("const K{k}: {t} = {call}\n"));
                    g.line(&format!("if \"{{K{k}}}\" != \"{{{call}}}\" {{ print(\"constant {k}: {{K{k}}}\"); exit(3) }}"));
                }
            }
        }
        g.line("print(table)\nprint(text)\n}");
        g.out.extend(consts);
        g.out
    }
}

fn rounds(default: u64) -> u64 {
    std::env::var("CLAUDIUM_FUZZ").ok().and_then(|v| v.parse().ok()).unwrap_or(default)
}
/// Where to start, so that not every run looks at the same programs.
fn first() -> u64 {
    std::env::var("CLAUDIUM_SEED").ok().and_then(|v| v.parse().ok()).unwrap_or(0)
}
struct Dir(PathBuf);
impl Dir {
    fn new(name: &str) -> Dir {
        let d = std::env::temp_dir().join(format!("claudium-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        Dir(d)
    }
}
impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
fn claudium(args: &[&str], file: &PathBuf) -> Output {
    // `timeout` turns an endless loop into a failure.
    Command::new("timeout").arg("20").arg(EXE).args(args).arg(file).stdin(Stdio::null()).output().unwrap()
}
fn on_all_cores(n: u64, f: impl Fn(u64) + Sync) {
    let next = std::sync::atomic::AtomicU64::new(0);
    std::thread::scope(|s| {
        for _ in 0..std::thread::available_parallelism().map_or(1, |n| n.get()) {
            s.spawn(|| loop {
                let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                if i >= n {
                    break;
                }
                f(i);
            });
        }
    });
}

#[test]
fn both_backends_agree() {
    let dir = Dir::new("agree");
    let base = first();
    on_all_cores(rounds(60), |i| {
        let seed = base + i;
        let file = dir.0.join(format!("{seed}.cld"));
        let text = Gen::program(seed);
        std::fs::write(&file, &text).unwrap();
        let a = claudium(&["run", "--check-memory"], &file);
        let b = claudium(&["run", "--check-memory", "--release"], &file);
        let show = |o: &Output| format!("exit {:?}\n{}{}", o.status.code(), String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
        if a.status.code() != Some(0) || a.stdout != b.stdout || a.status != b.status {
            let keep = std::env::temp_dir().join(format!("claudium-seed-{seed}.cld"));
            std::fs::write(&keep, &text).unwrap();
            panic!("seed {seed}, saved as {}\n--- everyday\n{}\n--- release\n{}", keep.display(), show(&a), show(&b));
        }
    });
}

#[test]
fn damaged_source_never_crashes_the_compiler() {
    let dir = Dir::new("damage");
    let mut good: Vec<Vec<u8>> = std::fs::read_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/ok")).unwrap().filter_map(|e| std::fs::read(e.unwrap().path()).ok()).collect();
    good.sort();
    let bits: [&[u8]; 26] = [b" is ", b"\"\"\"", b"..=", b" by -", b"| ", b"a: ", b"{x:08.2}", b" else {",b"{", b"}", b"(", b")", b"\"", b"[", b"mut ", b"move ", b"<", b"::", b"\n", b"99999999999999999999", b"..", b"=> ", b"\\", b"\xff", b"fn ", b"0"];
    on_all_cores(rounds(400), |i| {
        let mut r = Rng(first() + i);
        let mut t = r.pick(&good).clone();
        for _ in 0..1 + r.below(4) {
            let at = r.below(t.len());
            match r.below(5) {
                0 => t.truncate(at.max(1)),
                1 => drop(t.drain(at..(at + 1 + r.below(12)).min(t.len()))),
                2 => {
                    let from = r.below(t.len());
                    let piece = t[from..(from + r.below(40)).min(t.len())].to_vec();
                    t.splice(at..at, piece);
                }
                3 => t[at] = b' ' + r.below(95) as u8,
                _ => {
                    let b = *r.pick(&bits);
                    t.splice(at..at, b.iter().copied());
                }
            }
            if t.is_empty() {
                t.push(b' ');
            }
        }
        let file = dir.0.join(format!("{i}.cld"));
        std::fs::write(&file, &t).unwrap();
        let o = claudium(&["build", "--out", dir.0.join(format!("{i}")).to_str().unwrap()], &file);
        if !matches!(o.status.code(), Some(0 | 1)) {
            let keep = std::env::temp_dir().join(format!("claudium-damage-{i}.cld"));
            std::fs::write(&keep, &t).unwrap();
            panic!("round {i}, saved as {}\nexit {:?}\n{}", keep.display(), o.status.code(), String::from_utf8_lossy(&o.stderr));
        }
    });
}

/// Whatever the formatter accepts it must leave as it is the second time. That only space
/// changes it checks itself, and calls anything else a bug.
#[test]
fn formatting_twice_changes_nothing() {
    let dir = Dir::new("layout");
    let mut good: Vec<Vec<u8>> = ["/tests/ok", "/std"].iter().flat_map(|d| std::fs::read_dir(format!("{}{d}", env!("CARGO_MANIFEST_DIR"))).unwrap()).filter_map(|e| std::fs::read(e.unwrap().path()).ok()).collect();
    good.sort();
    let done = std::sync::atomic::AtomicU64::new(0);
    let n = rounds(400);
    on_all_cores(n, |i| {
        let mut r = Rng((first() + i) ^ 0xF0F0);
        let mut t = if i % 4 == 0 { Gen::program(first() + i).into_bytes() } else { r.pick(&good).clone() };
        for _ in 0..1 + r.below(8) {
            let at = r.below(t.len());
            // Mostly where there is space already, so that many still are programs.
            let at = t[at..].iter().position(|b| b" \n(,{".contains(b)).map_or(at, |k| at + k);
            match r.below(6) {
                0 if t[at] == b' ' => drop(t.remove(at)),
                1 => t.insert(at + 1, b'\n'),
                2 => drop(t.splice(at..at, *b" // x\n")),
                3 => drop(t.splice(at + 1..at + 1, *b"\n\n\n")),
                4 => drop(t.splice(at..at, *b" /* y */ ")),
                _ => t.insert(at, *r.pick(&[b' ', b'\t', b'\r'])),
            }
        }
        let file = dir.0.join(format!("{i}.cld"));
        std::fs::write(&file, &t).unwrap();
        let first = claudium(&["fmt"], &file);
        let fail = |what: &str, o: &Output| {
            let keep = std::env::temp_dir().join(format!("claudium-layout-{i}.cld"));
            std::fs::write(&keep, &t).unwrap();
            panic!("round {i}, saved as {}: {what}\n{}", keep.display(), String::from_utf8_lossy(&o.stderr));
        };
        match first.status.code() {
            Some(0) => {
                done.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let again = claudium(&["fmt", "--check"], &file);
                if again.status.code() != Some(0) {
                    fail("changed again", &again);
                }
            }
            Some(1) if !String::from_utf8_lossy(&first.stderr).contains("bug in the compiler") => {}
            _ => fail("failed", &first),
        }
    });
    let done = done.into_inner();
    // About a third are. A quarter was too much to ask of 100 rounds, which failed by chance.
    assert!(done * 10 > n, "only {done} of {n} were programs");
}
