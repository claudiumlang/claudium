//! `export fn`: functions that C can call, and the header that tells it how.
use super::*;
use std::fmt::Write;

/// C's own words, and those of C++, which reads the header too.
const WORDS: &str = " alignas alignof and and_eq asm atomic_cancel atomic_commit atomic_noexcept auto bitand bitor bool break case catch char char8_t char16_t char32_t class compl concept const consteval constexpr constinit const_cast continue co_await co_return co_yield decltype default delete do double dynamic_cast else enum explicit export extern false float for friend goto if inline int long mutable namespace new noexcept not not_eq nullptr operator or or_eq private protected public register reinterpret_cast requires restrict return short signed sizeof static static_assert static_cast struct switch template this thread_local throw true try typedef typeid typename typeof typeof_unqual union unsigned using virtual void volatile wchar_t while xor xor_eq ";
/// A name as the header can have it.
fn c_word(n: &str) -> String {
    if WORDS.contains(&format!(" {n} ")) { format!("{n}_") } else { n.into() }
}

impl Lower {
    pub(super) fn exports(&mut self) {
        self.m.header = "// Made by claudium. Changes are lost with the next build.\n#pragma once\n#include <stdbool.h>\n#include <stdint.h>\n".into();
        let mut known = vec![];
        for d in 0..self.t.fns.len() as u32 {
            if !self.t.fns[d as usize].0.export {
                continue;
            }
            if let Err(e) = self.export(d, &mut known) {
                self.t.errs.push(e);
            }
        }
        if !self.m.funcs.iter().any(|f| f.export) && self.m.kind != Kind::Program {
            let pos = Pos { file: self.main_file, line: 1, col: 1 };
            self.t.errs.push(Error { pos, msg: "nothing in here can be called from outside".into(), help: Some("write `export` before a function: `export fn add(a: i64, b: i64) -> i64 { a + b }`".into()) });
        }
    }
    /// A function with C's way of passing things that calls the real one.
    fn export(&mut self, d: u32, known: &mut Vec<Ty>) -> Res<()> {
        let decl = self.t.fns[d as usize].0.clone();
        if !decl.generics.is_empty() {
            return err_help(decl.pos, "an exported function cannot have type parameters", "export one that calls it with fixed types");
        }
        if c_word(decl.name.str()) != decl.name.str() {
            return err_help(decl.pos, format!("`{}` means something else in C or C++", decl.name), "give the exported function another name");
        }
        if self.m.funcs.iter().any(|f| f.export && f.name == decl.name.str()) {
            return err(decl.pos, format!("`{}` is exported twice", decl.name));
        }
        let (f, sig) = self.plain_instance(d, vec![])?;
        let (ps, ret) = self.sig(sig);
        let mut c_params = vec![];
        for (p, (m, t)) in decl.params.iter().zip(&ps) {
            let plain = |s: &mut Self, t: Ty| s.t.layout(t).copy;
            let help = "numbers, bools, `ptr`, strings, lists of plain values, and structs of plain values can";
            let ok = match self.t.k(*t).clone() {
                Tk::Str => *m == Mode::Read,
                Tk::List(e) => *m == Mode::Read && plain(self, e),
                Tk::Struct(..) | Tk::Array(..) => *m != Mode::Move && plain(self, *t),
                _ => self.t.scalar(*t).is_some(),
            };
            if !ok {
                let word = if *m == Mode::Mut { "`mut` " } else { "" };
                return err_help(p.pos, format!("C cannot pass a {word}{}", self.t.name(*t)), help);
            }
            let word = c_word(p.name.str());
            c_params.push(match self.t.k(*t).clone() {
                Tk::Str => format!("const char *{word}"),
                Tk::List(e) => format!("const {}*{word}, int64_t {}_len", self.c_type(e, known, p.pos)?, p.name),
                Tk::Array(mut e, _) => {
                    // Rows of a table are arrays too, and one follows the other.
                    while let Tk::Array(x, _) = *self.t.k(e) {
                        e = x;
                    }
                    format!("{}{}*{word}", if *m == Mode::Mut { "" } else { "const " }, self.c_type(e, known, p.pos)?)
                }
                _ => {
                    let name = self.c_type(*t, known, p.pos)?;
                    match (m, self.t.scalar(*t)) {
                        (Mode::Mut, _) => format!("{name}*{word}"),
                        (_, None) => format!("const {name}*{word}"),
                        _ => format!("{name}{word}"),
                    }
                }
            });
        }
        if ret != UNIT && ret != NEVER && ret != STR && self.t.scalar(ret).is_none() {
            return err_help(decl.ret.pos, format!("C cannot receive {}", self.t.name(ret)), "return a number, a bool, a string or a `ptr`, or fill in a `mut` struct");
        }
        let c_ret = match ret {
            UNIT | NEVER => "void ".into(),
            STR => "const char *".into(),
            t => self.c_type(t, known, decl.ret.pos)?,
        };
        let all = if c_params.is_empty() { "void".into() } else { c_params.join(", ") };
        let _ = writeln!(self.m.header, "{}{c_ret}{}({all});", if ret == STR { "// The text is good until this thread calls a function that returns one again.\n" } else { "" }, decl.name);

        let id = self.sigs.len() as u32;
        self.sigs.push(self.sigs[f as usize].clone());
        self.m.funcs.push(Func { name: decl.name.str().into(), ..Func::default() });
        let widen = self.narrow(ret);
        self.begin(0, Rc::default(), if ret == STR { I64 } else if widen { I32 } else { ret });
        let mut ops = vec![];
        for (m, t) in &ps {
            let scalar = self.t.scalar(*t).filter(|_| *m != Mode::Mut);
            let v = self.param(scalar.unwrap_or(T::I64), PAttr::Plain);
            if let Tk::List(_) = self.t.k(*t) {
                let (n, a) = (self.param(T::I64, PAttr::Plain), self.slot(*t));
                for (i, o) in [O::V(v), O::V(n), O::C(0)].into_iter().enumerate() {
                    self.ins(I::Store(T::I64, a.plus(i as u32 * 8), o));
                }
                ops.push(self.lea(a));
            } else {
                ops.push(O::V(v));
            }
        }
        if self.m.kind == Kind::Library {
            self.std_call("__enter_lib", &[]);
        }
        for (o, (_, t)) in ops.iter_mut().zip(&ps) {
            if *t == STR {
                let a = self.slot(STR);
                let at = self.lea(a);
                self.std_call("__c_view", &[at, *o]);
                *o = at;
            }
        }
        let mut out = None;
        if ret == STR {
            let a = self.slot(STR);
            let o = self.lea(a);
            ops.insert(0, o);
            out = Some(a);
        }
        let mut r = self.t.scalar(ret).map(|t| O::V(self.v(t)));
        self.ins(I::Call(if let Some(O::V(v)) = r { Some(v) } else { None }, f, ops));
        if let Some(a) = out {
            let o = self.lea(a);
            r = Some(self.std_call("__keep_str", &[o]));
            self.drop_at(a, STR);
        }
        if self.m.kind == Kind::Library {
            self.std_call("flush", &[]);
        }
        if let (true, Some(o)) = (widen, r) {
            r = Some(self.cast(ret, I32, o, decl.pos)?);
        }
        self.term(if ret == NEVER { Term::Unreachable } else { Term::Ret(r) });
        self.finish(id);
        self.m.funcs[id as usize].export = true;
        // Not a library function: those may be left out or renamed.
        self.m.funcs[id as usize].lib = false;
        Ok(())
    }
    /// The name of a type in C, with a space after it. Structs are written to
    /// the header the first time. What C has no type for is an error: with a guess it would
    /// see other sizes, and write past the end of a value.
    fn c_type(&mut self, t: Ty, known: &mut Vec<Ty>, pos: Pos) -> Res<String> {
        Ok(match self.t.k(t).clone() {
            Tk::Bool => "bool ".into(),
            Tk::Int(b, s) => format!("{}int{b}_t ", if s { "" } else { "u" }),
            Tk::Float(32) => "float ".into(),
            Tk::Float(_) => "double ".into(),
            Tk::Ptr => "void *".into(),
            Tk::Enum(d, _) if self.t.scalar(t).is_some() => {
                let e = self.t.enums[d as usize].0.clone();
                if !known.contains(&t) {
                    known.push(t);
                    let names: Vec<String> = e.variants.iter().map(|v| format!("{}_{}", e.name, v.0)).collect();
                    let _ = writeln!(self.m.header, "enum {{ {} }};\ntypedef int32_t {};", names.join(", "), c_word(e.name.str()));
                }
                format!("{} ", c_word(e.name.str()))
            }
            Tk::Struct(..) => {
                let name: String = self.t.name(t).chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).collect();
                let name = c_word(&name);
                if !known.contains(&t) {
                    known.push(t);
                    let mut body = String::new();
                    for (n, mut f, _) in self.t.fields(t).list.clone() {
                        let mut dims = String::new();
                        while let Tk::Array(e, n) = *self.t.k(f) {
                            let _ = write!(dims, "[{n}]");
                            f = e;
                        }
                        let _ = write!(body, " {}{}{dims};", self.c_type(f, known, pos)?, c_word(n.str()));
                    }
                    let _ = writeln!(self.m.header, "typedef {} {{{body} }} {name};", if self.t.is_union(t) { "union" } else { "struct" });
                }
                format!("{name} ")
            }
            _ => return err_help(pos, format!("C has no type for {}", self.t.name(t)), "use numbers, bools, `ptr`, enums without values, and arrays and structs of these"),
        })
    }
}
