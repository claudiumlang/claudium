//! Types, declarations in scope, and memory layout.
use crate::ast::*;
use crate::ir::T;
use crate::lsp::{Note, Notes};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

pub type Ty = u32;
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub enum Tk {
    Unit,
    Never,
    Bool,
    Int(u8, bool),
    Float(u8),
    Str,
    Ptr,
    Struct(u32, Vec<Ty>),
    Enum(u32, Vec<Ty>),
    List(Ty),
    Soa(Ty),
    Array(Ty, u64),
    /// A vector the CPU works on as a whole, laid out like an array.
    Lanes(Ty, u64),
    Tuple(Vec<Ty>),
    /// One particular function, passed as an argument.
    Fn(u32, Vec<Ty>),
    /// One particular `fn(...) { ... }` passed as an argument: its compiled
    /// function and its `Sig`. The value is the address of what it uses.
    Code(u32, Ty),
    /// Any function with these parameters. 16 bytes: the code, and a block of
    /// memory with what it captured, or 0. That block holds its size, how to
    /// free and how to copy the captures, then the captures as a tuple.
    Sig(Vec<(Mode, Ty)>, Ty),
    /// 8 bytes: the address of a value in memory of its own.
    Boxed(Ty),
    /// 16 bytes: the address of a value, and of the table for its type and
    /// this interface: size, how to free, how to copy, then each function.
    Any(u32),
}
// The first ids, in the order `Types::new` creates them.
pub const UNIT: Ty = 0;
pub const NEVER: Ty = 1;
pub const BOOL: Ty = 2;
#[allow(dead_code)]
pub const I8: Ty = 3;
#[allow(dead_code)]
pub const I16: Ty = 4;
pub const I32: Ty = 5;
pub const I64: Ty = 6;
pub const U8: Ty = 7;
#[allow(dead_code)]
pub const U16: Ty = 8;
#[allow(dead_code)]
pub const U32: Ty = 9;
pub const U64: Ty = 10;
pub const F32: Ty = 11;
pub const F64: Ty = 12;
pub const STR: Ty = 13;
pub const PTR: Ty = 14;
const NAMES: [&str; 15] = ["()", "never", "bool", "i8", "i16", "i32", "i64", "u8", "u16", "u32", "u64", "f32", "f64", "str", "ptr"];

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Layout {
    pub size: u32,
    pub align: u32,
    /// Plain bytes: nothing to free, assignment duplicates.
    pub copy: bool,
}
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Def {
    Fn(u32),
    Struct(u32),
    Enum(u32),
    Const(u32),
    Ext(u32),
    Variant(u32, u32),
    Iface(u32),
}
pub struct Iface {
    pub d: Rc<IfaceDecl>,
    pub file: u32,
    /// Its functions, in `Types::fns`; for operators only the name matters.
    pub fns: Vec<u32>,
}
pub struct Impl {
    pub d: Rc<ImplDecl>,
    pub file: u32,
    /// Position of the interface, filled in once all files are read.
    pub iface: u32,
    pub fns: Vec<(Sym, u32)>,
}
pub fn is_op(n: Sym) -> bool {
    !n.str().starts_with(|c: char| c == '_' || c.is_ascii_alphabetic())
}
pub struct Fields {
    pub list: Vec<(Sym, Ty, u32)>,
}
pub struct Variants {
    pub list: Vec<(Sym, Vec<(Ty, u32)>)>,
}
pub struct ExtDecl {
    pub d: FnDecl,
    pub lib: String,
    pub file: u32,
}

#[derive(Clone)]
pub struct Env {
    pub file: u32,
    pub gen: Rc<Vec<(Sym, Ty)>>,
}

#[derive(Default)]
pub struct Types {
    pub kinds: Vec<Tk>,
    /// How many types are inside each other in it, for each of `kinds`.
    deep: Vec<u32>,
    /// One was found that needs ever larger ones, so nothing new is made any more.
    grows: bool,
    ids: HashMap<Tk, Ty>,
    layouts: HashMap<Ty, Option<Layout>>,
    fields: HashMap<Ty, Rc<Fields>>,
    variants: HashMap<Ty, Rc<Variants>>,
    pub fns: Vec<(Rc<FnDecl>, u32)>,
    pub structs: Vec<(Rc<StructDecl>, u32)>,
    pub enums: Vec<(Rc<EnumDecl>, u32)>,
    pub consts: Vec<(Rc<ConstDecl>, u32)>,
    pub exts: Vec<ExtDecl>,
    pub ifaces: Vec<Iface>,
    pub impls: Vec<Impl>,
    /// The interface that declares this function.
    pub iface_of: HashMap<u32, u32>,
    /// Operators declared for the program's own types.
    pub ops: HashMap<Sym, Vec<u32>>,
    /// Constant integers that took running code to work out.
    pub const_vals: HashMap<u32, i64>,
    /// Per file: its own names, then the names of the files it imports.
    pub scopes: Vec<HashMap<Sym, Def>>,
    pub imports: Vec<Vec<u32>>,
    pub errs: Vec<Error>,
    /// The type that was asked for last, for errors about types that no declaration names.
    at: Pos,
    /// Filled in for the language server.
    pub notes: Option<Rc<RefCell<Notes>>>,
    pub is_std: Vec<bool>,
}

/// More types than this inside each other are taken for endless.
const MAX_DEEP: u32 = 64;
/// Bigger values belong in lists; the stack is usually 8 MB.
const MAX_VALUE: u64 = 1 << 20;

impl Types {
    pub fn new() -> Types {
        let mut t = Types::default();
        for k in [Tk::Unit, Tk::Never, Tk::Bool, Tk::Int(8, true), Tk::Int(16, true), Tk::Int(32, true), Tk::Int(64, true),
            Tk::Int(8, false), Tk::Int(16, false), Tk::Int(32, false), Tk::Int(64, false), Tk::Float(32), Tk::Float(64), Tk::Str, Tk::Ptr] {
            t.id(k);
        }
        t
    }
    pub fn id(&mut self, k: Tk) -> Ty {
        if let Some(&i) = self.ids.get(&k) {
            return i;
        }
        let i = self.kinds.len() as Ty;
        let deep = |t: &Ty| self.deep[*t as usize] + 1;
        let deep = match &k {
            Tk::Struct(_, a) | Tk::Enum(_, a) | Tk::Tuple(a) | Tk::Fn(_, a) => a.iter().map(deep).max(),
            Tk::List(e) | Tk::Soa(e) | Tk::Array(e, _) | Tk::Lanes(e, _) | Tk::Boxed(e) | Tk::Code(_, e) => Some(deep(e)),
            Tk::Sig(a, r) => a.iter().map(|a| &a.1).chain([r]).map(deep).max(),
            _ => None,
        };
        self.deep.push(deep.unwrap_or(0));
        self.kinds.push(k.clone());
        self.ids.insert(k, i);
        i
    }
    pub fn k(&self, t: Ty) -> &Tk {
        &self.kinds[t as usize]
    }
    pub fn name(&self, t: Ty) -> String {
        // Written out, a type can be endlessly longer than it is deep.
        if self.deep[t as usize] > 12 {
            return "...".into();
        }
        let args = |a: &[Ty]| if a.is_empty() { String::new() } else { format!("<{}>", a.iter().map(|t| self.name(*t)).collect::<Vec<_>>().join(", ")) };
        match self.k(t) {
            Tk::Struct(d, a) => format!("{}{}", self.structs[*d as usize].0.name, args(a)),
            Tk::Enum(d, a) => format!("{}{}", self.enums[*d as usize].0.name, args(a)),
            Tk::List(e) => format!("[{}]", self.name(*e)),
            Tk::Soa(e) => format!("soa [{}]", self.name(*e)),
            Tk::Array(e, n) => format!("[{}; {n}]", self.name(*e)),
            Tk::Lanes(e, n) => format!("{}x{n}", self.name(*e)),
            Tk::Fn(d, _) => format!("function {}", self.fns[*d as usize].0.name),
            Tk::Code(_, s) => self.name(*s),
            Tk::Boxed(e) => format!("box {}", self.name(*e)),
            Tk::Any(i) => format!("any {}", self.ifaces[*i as usize].d.name),
            Tk::Tuple(a) => format!("({})", a.iter().map(|t| self.name(*t)).collect::<Vec<_>>().join(", ")),
            Tk::Sig(a, r) => {
                let word = |m: Mode| match m {
                    Mode::Read => "",
                    Mode::Mut => "mut ",
                    Mode::Move => "move ",
                };
                let a = a.iter().map(|(m, t)| format!("{}{}", word(*m), self.name(*t))).collect::<Vec<_>>().join(", ");
                let r = if *r == UNIT { String::new() } else { format!(" -> {}", self.name(*r)) };
                format!("fn({a}){r}")
            }
            _ => NAMES[t as usize].into(),
        }
    }
    pub fn lookup(&self, file: u32, n: Sym, pos: Pos) -> Res<Option<Def>> {
        let d = self.lookup_in(file, n, pos)?;
        if let (Some(_), Some(d)) = (&self.notes, d) {
            let def = match d {
                Def::Fn(i) => self.fns[i as usize].0.pos,
                Def::Struct(i) => self.structs[i as usize].0.pos,
                Def::Enum(i) | Def::Variant(i, _) => self.enums[i as usize].0.pos,
                Def::Const(i) => self.consts[i as usize].0.pos,
                Def::Ext(i) => self.exts[i as usize].d.pos,
                Def::Iface(i) => self.ifaces[i as usize].d.pos,
            };
            self.note(pos, n, String::new(), Some(def));
        }
        Ok(d)
    }
    pub fn note(&self, pos: Pos, n: Sym, text: String, def: Option<Pos>) {
        if let Some(x) = &self.notes {
            if pos.line > 0 && !self.is_std[pos.file as usize] {
                x.borrow_mut().list.push(Note { pos, name: n.str().into(), text, def });
            }
        }
    }
    fn lookup_in(&self, file: u32, n: Sym, pos: Pos) -> Res<Option<Def>> {
        if let Some(d) = self.scopes[file as usize].get(&n) {
            return Ok(Some(*d));
        }
        let mut found = None;
        for &i in &self.imports[file as usize] {
            if let Some(d) = self.scopes[i as usize].get(&n) {
                if found.is_some_and(|f| f != *d) {
                    return err_help(pos, format!("`{n}` exists in more than one imported file"), "rename one of them");
                }
                found = Some(*d);
            }
        }
        // File 0 is the prelude; every file sees it, and any file may hide it.
        Ok(found.or_else(|| self.scopes[0].get(&n).copied()))
    }

    pub fn resolve(&mut self, t: &TyE, env: &Env) -> Res<Ty> {
        if t.pos.line > 0 {
            self.at = t.pos;
        }
        let known = self.kinds.len();
        let r = self.resolved(t, env)?;
        // `struct A<T> { more: [A<[T]>] }` needs another type for each one it makes.
        if self.deep[r as usize] > MAX_DEEP || self.grows && r as usize >= known && self.deep[r as usize] > 4 {
            let first = !std::mem::replace(&mut self.grows, true);
            if !first && !self.errs.is_empty() {
                return Ok(I64);
            }
            return err_help(t.pos, "this type needs endless versions of itself with ever larger types", "a type can contain itself only with the same type arguments");
        }
        Ok(r)
    }
    fn resolved(&mut self, t: &TyE, env: &Env) -> Res<Ty> {
        Ok(match &t.k {
            TyK::Unit => UNIT,
            TyK::List(e) => {
                let e = self.resolve(e, env)?;
                self.value_ty(e, t.pos)?;
                self.id(Tk::List(e))
            }
            TyK::Soa(e) => {
                let e = self.resolve(e, env)?;
                let ok = matches!(self.k(e), Tk::Struct(..)) && self.fields(e).list.iter().all(|f| self.scalar(f.1).is_some()) && self.flag_at(e).is_none();
                if !ok {
                    return err_help(t.pos, format!("`soa` needs a struct whose fields are all plain numbers or bools, not {}", self.name(e)), "use an ordinary list");
                }
                self.id(Tk::Soa(e))
            }
            TyK::Array(e, n) => {
                let e = self.resolve(e, env)?;
                self.value_ty(e, t.pos)?;
                let n = self.const_int(n, env)?;
                let sz = self.layout(e).size as u64;
                if n < 0 || (n as u64).saturating_mul(sz) > MAX_VALUE {
                    return err_help(t.pos, format!("array of {n} items does not fit on the stack (limit 1 MB)"), "use a list: `list(n, value)`");
                }
                self.id(Tk::Array(e, n as u64))
            }
            TyK::Tuple(a) => {
                let a = a.iter().map(|a| self.resolve(a, env)).collect::<Res<Vec<_>>>()?;
                for x in &a {
                    self.value_ty(*x, t.pos)?;
                }
                self.id(Tk::Tuple(a))
            }
            TyK::Fn(a, r, _) => {
                let a = a.iter().map(|(m, a)| Ok((*m, self.resolve(a, env)?))).collect::<Res<Vec<_>>>()?;
                for x in &a {
                    self.value_ty(x.1, t.pos)?;
                }
                let r = self.resolve(r, env)?;
                self.id(Tk::Sig(a, r))
            }
            TyK::Boxed(e) => {
                let e = self.resolve(e, env)?;
                self.value_ty(e, t.pos)?;
                self.id(Tk::Boxed(e))
            }
            TyK::Any(n) => {
                let i = self.iface(*n, env.file, t.pos)?;
                self.any_ok(i, t.pos)?;
                self.id(Tk::Any(i))
            }
            TyK::Name(n, args) => {
                if let Some((_, t)) = env.gen.iter().find(|g| g.0 == *n) {
                    return Ok(*t);
                }
                let args = args.iter().map(|a| self.resolve(a, env)).collect::<Res<Vec<_>>>()?;
                let want = match self.lookup(env.file, *n, t.pos)? {
                    Some(Def::Struct(d)) => (self.structs[d as usize].0.generics.len(), Tk::Struct(d, args.clone())),
                    Some(Def::Enum(d)) => (self.enums[d as usize].0.generics.len(), Tk::Enum(d, args.clone())),
                    Some(Def::Iface(_)) => {
                        let help = format!("write `any {n}` for a value of any type that has it, or `<T: {n}>` after the function's name");
                        return err_help(t.pos, format!("`{n}` is an interface, not a type"), help);
                    }
                    _ => match NAMES.iter().position(|x| *x == n.str()) {
                        Some(i) if args.is_empty() => return Ok(i as Ty),
                        _ if args.is_empty() && self.lanes(n.str()).is_some() => return Ok(self.lanes(n.str()).unwrap()),
                        _ => {
                            let help = match n.str() {
                                "int" | "isize" | "usize" => "use i64",
                                "float" | "double" => "use f64",
                                "string" | "String" => "use str",
                                "char" | "byte" => "use u8",
                                _ => return Err(self.unknown("type", *n, env.file, t.pos, &[])),
                            };
                            return err_help(t.pos, format!("unknown type `{n}`"), help);
                        }
                    },
                };
                if want.0 != args.len() {
                    return err(t.pos, format!("`{n}` takes {} type argument(s), found {}", want.0, args.len()));
                }
                for a in &args {
                    // `Thread<()>` is fine; a field of type `()` is not.
                    if *a != UNIT {
                        self.value_ty(*a, t.pos)?;
                    }
                }
                self.id(want.1)
            }
        })
    }
    /// `f32x8` and the like: 16, 32 or 64 bytes of numbers.
    pub fn lanes(&mut self, n: &str) -> Option<Ty> {
        let (e, n) = n.split_once('x')?;
        let e = NAMES.iter().position(|x| *x == e).filter(|e| (I8..=F64).contains(&(*e as Ty)))? as Ty;
        let count: u64 = n.parse().ok().filter(|c: &u64| c.to_string() == n && *c <= 64)?;
        let bytes = count * self.scalar(e)?.size() as u64;
        matches!(bytes, 16 | 32 | 64).then(|| self.id(Tk::Lanes(e, count)))
    }
    /// The error for a name that means nothing here, with what was probably meant.
    pub fn unknown(&self, what: &str, n: Sym, file: u32, pos: Pos, near: &[Sym]) -> Error {
        let library: Vec<String> = crate::STD[1..]
            .iter()
            .filter(|s| crate::doc::items(s.1).is_ok_and(|l| l.iter().any(|i| i.name == n.str())))
            .map(|s| format!("`import \"{}\"`", s.0))
            .collect();
        let files = self.imports[file as usize].iter().chain([&file, &0]);
        let names = files.flat_map(|f| self.scopes[*f as usize].keys()).chain(near).map(|n| n.str()).filter(|n| !n.starts_with("__"));
        let close = names.map(|x| (distance(x, n.str()), x)).min().filter(|x| x.0 <= (n.str().len() as u32 + 1) / 4);
        let help = match close {
            _ if !library.is_empty() => format!("add {}", library.join(" or ")),
            Some((_, x)) => format!("did you mean `{x}`?"),
            None => "check the spelling, or import the file that declares it".into(),
        };
        Error { pos, msg: format!("unknown {what} `{n}`"), help: Some(help) }
    }
    pub fn iface(&self, n: Sym, file: u32, pos: Pos) -> Res<u32> {
        match self.lookup(file, n, pos)? {
            Some(Def::Iface(i)) => Ok(i),
            Some(_) => err(pos, format!("`{n}` is not an interface")),
            None => Err(self.unknown("interface", n, file, pos, &[])),
        }
    }
    /// Can the type of a value be left open behind this interface?
    fn any_ok(&self, i: u32, pos: Pos) -> Res<()> {
        fn says(t: &TyE) -> bool {
            match &t.k {
                TyK::Name(n, a) => n.str() == "Self" || a.iter().any(says),
                TyK::List(t) | TyK::Soa(t) | TyK::Array(t, _) | TyK::Boxed(t) => says(t),
                TyK::Fn(a, r, _) => a.iter().any(|a| says(&a.1)) || says(r),
                TyK::Tuple(a) => a.iter().any(says),
                TyK::Unit | TyK::Any(_) => false,
            }
        }
        let d = &self.ifaces[i as usize].d;
        if d.fns.is_empty() {
            return err(pos, format!("`any {}` could do nothing, because the interface has no functions", d.name));
        }
        for f in &d.fns {
            let me = f.params.first().is_some_and(|p| matches!(&p.ty.k, TyK::Name(n, _) if n.str() == "Self"));
            let why = if is_op(f.name) {
                "is an operator, which needs two values of the same type"
            } else if !me {
                "does not start with a `self` parameter"
            } else if f.params[1..].iter().any(|p| says(&p.ty)) || says(&f.ret) {
                "uses `Self` for more than its first parameter"
            } else if f.generics.len() > 1 {
                "has type parameters"
            } else {
                continue;
            };
            return err_help(pos, format!("`any {}` is not possible: `{}` {why}", d.name, f.name), format!("use a type parameter: `<T: {}>`", d.name));
        }
        Ok(())
    }
    pub fn value_ty(&self, t: Ty, pos: Pos) -> Res<()> {
        match self.k(t) {
            Tk::Unit | Tk::Never | Tk::Fn(..) | Tk::Code(..) => err(pos, format!("{} cannot be stored in a value", self.name(t))),
            _ => Ok(()),
        }
    }
    pub fn const_int(&mut self, e: &Expr, env: &Env) -> Res<i64> {
        self.const_int_at(e, env, 0)
    }
    fn const_int_at(&mut self, e: &Expr, env: &Env, depth: u32) -> Res<i64> {
        if depth > 1000 {
            return err(e.pos, "this array length refers to itself, or has too many parts");
        }
        match &e.k {
            ExprK::Int(v) => Ok(*v as i64),
            ExprK::Name(n, _) => match self.lookup(env.file, *n, e.pos)? {
                Some(Def::Const(c)) if self.const_vals.contains_key(&c) => Ok(self.const_vals[&c]),
                Some(Def::Const(c)) => {
                    let (c, file) = self.consts[c as usize].clone();
                    self.const_int_at(&c.init, &Env { file, gen: Rc::default() }, depth + 1)
                }
                _ => err(e.pos, format!("`{n}` is not a constant number")),
            },
            ExprK::Bin(o, a, b) => {
                let (a, b) = (self.const_int_at(a, env, depth + 1)?, self.const_int_at(b, env, depth + 1)?);
                match o {
                    BinOp::Add => Ok(a.wrapping_add(b)),
                    BinOp::Sub => Ok(a.wrapping_sub(b)),
                    BinOp::Mul => Ok(a.wrapping_mul(b)),
                    BinOp::Div if b != 0 => Ok(a.wrapping_div(b)),
                    BinOp::Div => err(e.pos, "division by zero"),
                    BinOp::Shl => Ok(a.wrapping_shl(b as u32)),
                    _ => err(e.pos, "only + - * / << work in an array length"),
                }
            }
            _ => err_help(e.pos, "an array length must be a constant number", "give the number a name first: `const N: i64 = ...`; one that takes running code goes before its first use"),
        }
    }

    /// Matches a declared type against an actual one, filling in type parameters.
    pub fn unify(&mut self, p: &TyE, t: Ty, file: u32, names: &[Sym], got: &mut Vec<(Sym, Ty)>) {
        match (&p.k, self.k(t).clone()) {
            (TyK::Name(n, _), _) if names.contains(n) => {
                if t != NEVER && !got.iter().any(|g| g.0 == *n) {
                    got.push((*n, t));
                }
            }
            (TyK::Name(n, a), Tk::Struct(d, b)) if self.lookup(file, *n, p.pos).ok().flatten() == Some(Def::Struct(d)) => {
                a.iter().zip(b).for_each(|(a, b)| self.unify(a, b, file, names, got));
            }
            (TyK::Name(n, a), Tk::Enum(d, b)) if self.lookup(file, *n, p.pos).ok().flatten() == Some(Def::Enum(d)) => {
                a.iter().zip(b).for_each(|(a, b)| self.unify(a, b, file, names, got));
            }
            (TyK::List(a), Tk::List(b) | Tk::Soa(b)) | (TyK::Soa(a), Tk::Soa(b)) | (TyK::Array(a, _), Tk::Array(b, _)) | (TyK::Boxed(a), Tk::Boxed(b)) => self.unify(a, b, file, names, got),
            (TyK::Tuple(a), Tk::Tuple(b)) => a.iter().zip(b).for_each(|(a, b)| self.unify(a, b, file, names, got)),
            (TyK::Fn(a, r, _), Tk::Sig(b, s)) => {
                a.iter().zip(b).for_each(|(a, b)| self.unify(&a.1, b.1, file, names, got));
                self.unify(r, s, file, names, got);
            }
            // Values go into boxes and come out of them where needed.
            (TyK::Boxed(a), _) => self.unify(a, t, file, names, got),
            (_, Tk::Boxed(b)) => self.unify(p, b, file, names, got),
            _ => {}
        }
    }

    pub fn fields(&mut self, t: Ty) -> Rc<Fields> {
        if let Some(f) = self.fields.get(&t) {
            return f.clone();
        }
        let mut list = vec![];
        match self.k(t).clone() {
            Tk::Struct(d, args) => {
                let (decl, file) = self.structs[d as usize].clone();
                let env = Env { file, gen: Rc::new(decl.generics.iter().copied().zip(args).collect()) };
                for (n, te) in &decl.fields {
                    let ty = self.resolve(te, &env).and_then(|t| self.value_ty(t, te.pos).map(|_| t));
                    list.push((*n, self.ok(ty, I64), 0));
                }
            }
            Tk::Tuple(a) => list.extend(a.iter().enumerate().map(|(i, t)| (sym(&i.to_string()), *t, 0))),
            _ => unreachable!(),
        }
        // Published before offsets are known: a list field may mention this type.
        self.fields.insert(t, Rc::new(Fields { list: list.clone() }));
        let mut off = 0;
        let union = self.is_union(t);
        for f in &mut list {
            let l = self.layout(f.1);
            if union {
                continue;
            }
            f.2 = align(off, l.align);
            off = f.2 + l.size;
        }
        let r = Rc::new(Fields { list });
        self.fields.insert(t, r.clone());
        r
    }
    pub fn variants(&mut self, t: Ty) -> Rc<Variants> {
        if let Some(f) = self.variants.get(&t) {
            return f.clone();
        }
        let Tk::Enum(d, args) = self.k(t).clone() else { unreachable!() };
        let (decl, file) = self.enums[d as usize].clone();
        let env = Env { file, gen: Rc::new(decl.generics.iter().copied().zip(args).collect()) };
        let mut list = vec![];
        for (n, tys) in &decl.variants {
            let mut v = vec![];
            for te in tys {
                let ty = self.resolve(te, &env).and_then(|t| self.value_ty(t, te.pos).map(|_| t));
                v.push((self.ok(ty, I64), 0));
            }
            list.push((*n, v));
        }
        self.variants.insert(t, Rc::new(Variants { list: list.clone() }));
        for (_, v) in &mut list {
            let mut off = 4;
            for f in v {
                let l = self.layout(f.0);
                f.1 = align(off, l.align);
                off = f.1 + l.size;
            }
        }
        let r = Rc::new(Variants { list });
        self.variants.insert(t, r.clone());
        r
    }
    fn ok(&mut self, r: Res<Ty>, or: Ty) -> Ty {
        r.unwrap_or_else(|e| {
            self.errs.push(e);
            or
        })
    }
    /// Does the type have named or numbered parts?
    pub fn has_fields(&self, t: Ty) -> bool {
        matches!(self.k(t), Tk::Struct(..) | Tk::Tuple(_))
    }
    pub fn is_union(&self, t: Ty) -> bool {
        matches!(self.k(t), Tk::Struct(d, _) if self.structs[*d as usize].0.union)
    }
    /// Where a struct with a clean-up function keeps the byte that says it is
    /// in use. Values that were moved away are all zero and need no clean-up.
    pub fn flag_at(&mut self, t: Ty) -> Option<u32> {
        match self.k(t) {
            Tk::Struct(d, _) if self.structs[*d as usize].0.drop.is_some() => {}
            _ => return None,
        }
        let last = self.fields(t).list.last().copied();
        Some(last.map_or(0, |f| f.2 + self.layout(f.1).size))
    }
    /// The first type inside `t`, or `t` itself, for which `f` says yes.
    pub fn inside(&mut self, t: Ty, f: &dyn Fn(&Types, Ty) -> bool) -> Option<Ty> {
        fn go(s: &mut Types, t: Ty, f: &dyn Fn(&Types, Ty) -> bool, seen: &mut Vec<Ty>) -> Option<Ty> {
            if seen.contains(&t) {
                return None;
            }
            seen.push(t);
            if f(s, t) {
                return Some(t);
            }
            let parts: Vec<Ty> = match *s.k(t) {
                Tk::List(e) | Tk::Array(e, _) | Tk::Lanes(e, _) | Tk::Boxed(e) => vec![e],
                Tk::Struct(..) | Tk::Tuple(_) => s.fields(t).list.iter().map(|f| f.1).collect(),
                Tk::Enum(..) => s.variants(t).list.iter().flat_map(|v| v.1.iter().map(|p| p.0)).collect(),
                _ => vec![],
            };
            parts.into_iter().find_map(|p| go(s, p, f, seen))
        }
        go(self, t, f, &mut vec![])
    }
    /// The register type, for values that fit in one register.
    pub fn scalar(&self, t: Ty) -> Option<T> {
        Some(match self.k(t) {
            Tk::Bool | Tk::Int(8, _) => T::I8,
            Tk::Int(16, _) => T::I16,
            Tk::Int(32, _) => T::I32,
            Tk::Int(..) | Tk::Ptr | Tk::Code(..) => T::I64,
            Tk::Float(32) => T::F32,
            Tk::Float(_) => T::F64,
            Tk::Enum(d, _) if self.enums[*d as usize].0.variants.iter().all(|v| v.1.is_empty()) => T::I32,
            _ => return None,
        })
    }
    pub fn layout(&mut self, t: Ty) -> Layout {
        if let Some(s) = self.scalar(t) {
            return Layout { size: s.size(), align: s.size(), copy: true };
        }
        match self.layouts.get(&t) {
            Some(Some(l)) => return *l,
            Some(None) => {
                let pos = match self.k(t) {
                    Tk::Struct(d, _) => self.structs[*d as usize].0.pos,
                    Tk::Enum(d, _) => self.enums[*d as usize].0.pos,
                    _ => Pos::default(),
                };
                let name = self.name(t);
                self.errs.push(Error { pos, msg: format!("`{name}` contains itself, so its size would be infinite"), help: Some(format!("put it in memory of its own: `box {name}`")) });
                return Layout { size: 8, align: 8, copy: true };
            }
            None => {}
        }
        self.layouts.insert(t, None);
        let (mut size, mut al, mut copy) = (0u64, 1, true);
        match self.k(t).clone() {
            Tk::Str | Tk::List(_) | Tk::Soa(_) => (size, al, copy) = (24, 8, false),
            Tk::Sig(..) | Tk::Any(_) => (size, al, copy) = (16, 8, false),
            Tk::Boxed(_) => (size, al, copy) = (8, 8, false),
            Tk::Array(e, n) | Tk::Lanes(e, n) => {
                let l = self.layout(e);
                (size, al, copy) = (l.size as u64 * n, l.align, l.copy);
            }
            Tk::Struct(..) | Tk::Tuple(_) => {
                let union = self.is_union(t);
                for f in &self.fields(t).list {
                    let l = self.layout(f.1);
                    if union {
                        size = size.max(l.size as u64);
                        al = al.max(l.align);
                        if !l.copy {
                            let Tk::Struct(d, _) = self.k(t) else { unreachable!() };
                            let d = &self.structs[*d as usize].0;
                            let te = &d.fields.iter().find(|x| x.0 == f.0).unwrap().1;
                            self.errs.push(Error { pos: te.pos, msg: format!("a union cannot hold {}, because nothing knows when to free it", self.name(f.1)), help: Some("use numbers, `ptr`, arrays and structs of these, or an enum".into()) });
                        }
                        continue;
                    }
                    size = align(size as u32, l.align) as u64 + l.size as u64;
                    al = al.max(l.align);
                    copy &= l.copy;
                }
                if self.flag_at(t).is_some() {
                    size += 1;
                    copy = false;
                }
            }
            Tk::Enum(..) => {
                (size, al) = (4, 4);
                for (_, v) in &self.variants(t).list {
                    let mut off = 4u64;
                    for f in v {
                        let l = self.layout(f.0);
                        off = align(off as u32, l.align) as u64 + l.size as u64;
                        al = al.max(l.align);
                        copy &= l.copy;
                    }
                    size = size.max(off);
                }
            }
            _ => {}
        }
        if size > MAX_VALUE {
            let pos = match self.k(t) {
                Tk::Struct(d, _) => self.structs[*d as usize].0.pos,
                Tk::Enum(d, _) => self.enums[*d as usize].0.pos,
                _ => self.at,
            };
            self.errs.push(Error { pos, msg: format!("a value of type {} is too large for the stack (limit 1 MB)", self.name(t)), help: Some("use a list".into()) });
            size = 8;
        }
        let l = Layout { size: align(size as u32, al).max(1), align: al, copy };
        self.layouts.insert(t, Some(l));
        l
    }
}
pub fn align(x: u32, a: u32) -> u32 {
    (x + a - 1) & !(a - 1)
}
/// How many letters to add, remove, change or swap with the next to get from one to the other.
fn distance(a: &str, b: &str) -> u32 {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    let mut before: Vec<u32> = vec![];
    let mut last: Vec<u32> = (0..=b.len() as u32).collect();
    for i in 1..=a.len() {
        let mut row = vec![i as u32];
        for j in 1..=b.len() {
            let mut d = (last[j - 1] + (a[i - 1] != b[j - 1]) as u32).min(last[j] + 1).min(row[j - 1] + 1);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                d = d.min(before[j - 2] + 1);
            }
            row.push(d);
        }
        before = std::mem::replace(&mut last, row);
    }
    last[b.len()]
}
