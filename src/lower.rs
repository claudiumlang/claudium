//! Checks types and ownership and produces IR, in one pass per function.
//!
//! Memory rule: all-zero bytes are a "nothing to free" value of every type.
//! Moving out of a variable copies its bytes and zeroes the source, so freeing
//! at the end of a scope never needs to know whether a move happened.
use crate::ast::*;
use crate::ir::*;
use crate::types::*;
use std::cell::Cell;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::rc::Rc;

mod call;
mod chars;
mod export;
mod consts;
mod debug;
mod func;
mod glue;
mod iface;
mod pattern;
mod raw;
mod simd;
mod store;
use glue::Glue;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Val {
    None,
    S(O),
    /// In memory. True: a fresh value the receiver must store or free.
    M(Addr, bool),
}
#[derive(Clone, Copy, Debug)]
struct Ex {
    ty: Ty,
    v: Val,
}
const NOTHING: Ex = Ex { ty: UNIT, v: Val::None };

#[derive(Clone, Copy, Debug)]
enum Loc {
    None,
    V(V),
    M(Addr),
    /// Item of a `soa` list: data pointer, capacity, position.
    Soa(V, V, O),
}
struct Var {
    name: Sym,
    ty: Ty,
    loc: Loc,
    mutable: bool,
    /// This variable frees its value; false for borrowed ones.
    owned: bool,
    /// Belongs to the function around this closure: position in `Fb::caps`.
    cap: Option<usize>,
    /// About where it is declared.
    pos: Pos,
}
/// A variable a closure could use from the function around it.
struct Cap {
    name: Sym,
    ty: Ty,
    /// Holds its value or its address, loaded at the start if it is used.
    reg: V,
    by_value: bool,
    used: Cell<bool>,
    wrote: bool,
}
struct Place {
    ty: Ty,
    loc: Loc,
    root: Option<Root>,
}
#[derive(Default)]
struct Scope {
    drops: Vec<(u32, Addr, Ty)>,
    names: usize,
}
/// A variable, and the fields that lead to a part of it. List positions are
/// left out: `a[0].b` and `a[1].b` count as the same part.
type Root = (usize, Vec<Sym>);
/// Parts whose value was given away, and where.
type Moved = BTreeMap<Root, Pos>;
struct Loop {
    label: Option<Sym>,
    brk: B,
    cont: B,
    scopes: usize,
    vars: usize,
    before: Moved,
    moved_out: Moved,
}
/// State of the function being lowered.
#[derive(Default)]
struct Fb {
    f: Func,
    /// What is being lowered. Line 0 for code nobody wrote.
    pos: Pos,
    cur: B,
    /// Whether the current block can run at all.
    reach: bool,
    live: Vec<bool>,
    depth: u32,
    vars: Vec<Var>,
    names: Vec<(Sym, usize)>,
    scopes: Vec<Scope>,
    /// Variables in use by reference: (variable, as `mut`).
    locks: Vec<(Root, bool)>,
    moved: Moved,
    loops: Vec<Loop>,
    /// What the loop that comes next is called.
    label: Option<Sym>,
    /// Registers of variables that can change after being read.
    changing: HashSet<V>,
    ret: Ty,
    sret: Option<Addr>,
    gen: Rc<Vec<(Sym, Ty)>>,
    file: u32,
    next_drop: u32,
    /// Scopes opened last in which no variable was declared so far.
    unnamed: u32,
    caps: Vec<Cap>,
    /// In a closure that owns its captures, which then never change.
    stored: bool,
    /// Inside `unsafe { }`.
    raw: bool,
    /// The list written next is only read, and only until the statement ends.
    brief: bool,
    /// The place looked for next is a list of which only one item changes.
    one_item: bool,
    /// Positions, and values that parts are taken of, that were worked out before the place
    /// they belong to is looked up: see `positions`.
    ready: Vec<(*const Expr, O)>,
    ready_base: Vec<(*const Expr, Place)>,
    /// The call written next may use up this variable, which gets a new value right after.
    spent: Option<Sym>,
    /// What a closure does, which is mostly called again and again.
    closure: bool,
    /// Only finding out what a closure returns, and how deep inside others.
    probe: bool,
    probes: u32,
}
struct Join {
    want: Option<Ty>,
    dst: Option<Addr>,
    discard: bool,
    ty: Option<Ty>,
    out: Val,
    end: B,
    moved: Moved,
}

#[derive(Clone, PartialEq, Eq, Hash)]
enum Key {
    Fn(u32, Vec<Ty>, Vec<Ty>),
    Glue(Glue, Ty),
    /// This function as a value.
    Wrap(u32, bool),
    /// This function, taking the address of its first parameter.
    ByAddress(u32),
    /// An interface's function for `any` value that has it, whose type this is.
    Open(u32, Ty),
}
struct Sig {
    ptys: Vec<Ty>,
    ret: Ty,
}

pub struct Lower {
    pub t: Types,
    pub files: Vec<String>,
    /// Which files belong to the built-in library. File 0 is the prelude.
    pub is_std: Vec<bool>,
    pub main_file: u32,
    /// Count live memory and report what is left at the end (--check-memory).
    pub check_memory: bool,
    /// Run what `tests` names many times, and measure it.
    pub bench: bool,
    pub m: Module,
    /// The text of each library file, and the bodies read from them so far.
    pub library: Vec<String>,
    bodies: HashMap<u32, Rc<crate::ast::Block>>,
    /// Closures passed as arguments: how many are inside each other, and
    /// whether calling one changes variables outside it.
    closures: HashMap<u32, (u32, bool)>,
    ids: HashMap<Key, u32>,
    sigs: Vec<Rc<Sig>>,
    /// Functions still to be made, and the place in the user's code that needed them first.
    queue: Vec<(u32, Key, Pos)>,
    /// That place for the function being made.
    asked: Pos,
    data_at: HashMap<Vec<u8>, u32>,
    consts: HashMap<u32, consts::Const>,
    /// Answers found so far: the `impl` of an interface for a type, the function
    /// for an operator, and the table for `any` with an interface and a type.
    impl_of: HashMap<(u32, Ty), Option<(usize, Vec<Ty>)>>,
    op_of: HashMap<(Sym, Vec<Ty>), Option<(u32, Vec<Ty>)>>,
    tables: HashMap<(u32, Ty), u32>,
    fb: Fb,
}

/// Whether nobody can notice when this is worked out.
fn plain(e: &Expr) -> bool {
    match &e.k {
        ExprK::Unit | ExprK::Int(_) | ExprK::Char(_) | ExprK::Float(_) | ExprK::Bool(_) | ExprK::Str(_) | ExprK::Name(..) | ExprK::Closure(_) => true,
        ExprK::Field(a, _) | ExprK::Un(_, a) | ExprK::Cast(a, _) => plain(a),
        ExprK::Index(a, b) | ExprK::Bin(_, a, b) => plain(a) && plain(b),
        ExprK::Slice(a, from, to) => plain(a) && from.iter().chain(to).all(|x| plain(x)),
        _ => false,
    }
}
fn plural(n: usize, w: &str) -> String {
    format!("{n} {w}{}", if n == 1 { "" } else { "s" })
}

impl Lower {
    pub fn new(t: Types, files: Vec<String>, is_std: Vec<bool>, main_file: u32) -> Lower {
        Lower {
            t,
            files,
            is_std,
            main_file,
            check_memory: false,
            bench: false,
            m: Module::default(),
            library: vec![],
            bodies: HashMap::new(),
            closures: HashMap::new(),
            ids: HashMap::new(),
            sigs: vec![],
            queue: vec![],
            asked: Pos::default(),
            data_at: HashMap::new(),
            consts: HashMap::new(),
            impl_of: HashMap::new(),
            op_of: HashMap::new(),
            tables: HashMap::new(),
            fb: Fb::default(),
        }
    }

    /// Lowers everything reachable from the user's functions. `tests` are run
    /// by position instead of `main` when present.
    pub fn run(mut self, tests: Option<Vec<u32>>, need_main: bool) -> Result<Module, Vec<Error>> {
        self.check_impls();
        self.all_consts();
        for i in 0..self.t.fns.len() {
            let (d, file) = self.t.fns[i].clone();
            if !self.is_std[file as usize] && d.generics.is_empty() {
                let env = Env { file, gen: Rc::default() };
                let tys: Res<Vec<Ty>> = d.params.iter().map(|p| self.t.resolve(&p.ty, &env)).collect();
                if let Err(e) = tys.and_then(|p| self.instance(i as u32, vec![], p)) {
                    self.t.errs.push(e);
                }
            }
        }
        // Declared types are checked even when unused.
        for i in 0..self.t.structs.len() {
            if self.t.structs[i].0.generics.is_empty() {
                let t = self.t.id(Tk::Struct(i as u32, vec![]));
                self.t.layout(t);
            }
        }
        for i in 0..self.t.enums.len() {
            if self.t.enums[i].0.generics.is_empty() {
                let t = self.t.id(Tk::Enum(i as u32, vec![]));
                self.t.layout(t);
            }
        }
        self.drain(0);
        self.exports();
        let used: HashSet<u32> = self.ids.keys().filter_map(|k| if let Key::Fn(d, ..) = k { Some(*d) } else { None }).collect();
        for (i, (d, file)) in self.t.fns.iter().enumerate() {
            if !self.is_std[*file as usize] && !d.generics.is_empty() && !used.contains(&(i as u32)) && !self.t.iface_of.contains_key(&(i as u32)) {
                self.m.unchecked.push((d.name.to_string(), d.pos));
            }
        }
        let main = if self.m.kind == Kind::Program { self.entry(tests, need_main) } else { Ok(u32::MAX) };
        self.drain(0);
        match main {
            Ok(id) if self.t.errs.is_empty() => {
                let mut m = std::mem::take(&mut self.m);
                m.main = id;
                prune(&mut m);
                // As in `Machine::new`.
                m.data.extend([0; 8]);
                self.shapes(&mut m);
                // A build ends soon, and freeing each small piece of the tree took a
                // tenth of a small one. An editor's server goes on for hours.
                if need_main {
                    std::mem::forget(self);
                }
                Ok(m)
            }
            r => {
                self.t.errs.extend(r.err());
                self.t.errs.sort_by_key(|e| (e.pos.file, e.pos.line, e.pos.col));
                self.t.errs.dedup_by(|a, b| a.pos == b.pos && a.msg == b.msg);
                Err(self.t.errs)
            }
        }
    }
    /// Makes the functions that wait, but not the first `from` of them.
    fn drain(&mut self, from: usize) {
        while self.queue.len() > from {
            let (id, key, asked) = self.queue.pop().unwrap();
            self.make(id, key, asked);
        }
    }
    fn make(&mut self, id: u32, key: Key, asked: Pos) {
        let before = std::mem::replace(&mut self.asked, asked);
        let r = match key {
            Key::Fn(d, targs, _) => self.fn_body(id, d, targs),
            Key::Glue(g, t) => self.glue_body(id, g, t),
            Key::Open(d, _) => self.any_body(id, d),
            Key::Wrap(..) | Key::ByAddress(_) => Ok(()),
        };
        if let Err(mut e) = r {
            if e.pos.line == 0 {
                e.pos = asked;
            }
            self.t.errs.push(e);
        }
        self.asked = before;
    }

    // ---- functions ----

    fn instance(&mut self, d: u32, targs: Vec<Ty>, ptys: Vec<Ty>) -> Res<u32> {
        let open = matches!((self.t.iface_of.get(&d), targs.first().map(|t| self.t.k(*t))), (Some(i), Some(Tk::Any(j))) if i == j);
        let (d, targs) = if open { (d, targs) } else { self.dispatch(d, targs)? };
        let key = if open { Key::Open(d, targs[0]) } else { Key::Fn(d, targs.clone(), ptys.clone()) };
        if let Some(&i) = self.ids.get(&key) {
            return Ok(i);
        }
        let (decl, file) = self.t.fns[d as usize].clone();
        if self.sigs.len() > 50_000 || targs.iter().any(|t| self.nesting(*t) > 12) {
            return err(decl.pos, format!("`{}` needs endless versions of itself with ever larger types", decl.name));
        }
        let env = Env { file, gen: Rc::new(decl.generics.iter().copied().zip(targs).collect()) };
        let ret = self.t.resolve(&decl.ret, &env)?;
        for (p, t) in decl.params.iter().zip(&ptys) {
            if !matches!(self.t.k(*t), Tk::Fn(..) | Tk::Code(..)) {
                self.t.value_ty(*t, p.pos)?;
            }
        }
        Ok(self.new_fn(key, decl.name.str(), Sig { ptys, ret }))
    }
    fn nesting(&self, t: Ty) -> u32 {
        match self.t.k(t) {
            Tk::Struct(_, a) | Tk::Enum(_, a) | Tk::Tuple(a) => 1 + a.iter().map(|t| self.nesting(*t)).max().unwrap_or(0),
            Tk::List(e) | Tk::Soa(e) | Tk::Array(e, _) | Tk::Boxed(e) => 1 + self.nesting(*e),
            _ => 0,
        }
    }
    fn new_fn(&mut self, key: Key, name: &str, sig: Sig) -> u32 {
        let id = self.sigs.len() as u32;
        self.ids.insert(key.clone(), id);
        self.sigs.push(Rc::new(sig));
        self.m.funcs.push(Func { name: format!("{name}.{id}"), ..Func::default() });
        let at = if self.fb.pos.line > 0 { self.fb.pos } else { self.asked };
        self.queue.push((id, key, at));
        id
    }
    fn std_fn(&mut self, name: &str) -> u32 {
        let Some(Def::Fn(d)) = self.t.scopes[0].get(&sym(name)).copied() else { panic!("library function {name} is missing") };
        let decl = self.t.fns[d as usize].0.clone();
        let env = Env { file: 0, gen: Rc::default() };
        let ptys = decl.params.iter().map(|p| self.t.resolve(&p.ty, &env).unwrap_or(I64)).collect();
        self.instance(d, vec![], ptys).unwrap_or(0)
    }
    /// Calls a library function whose parameters and result fit in registers.
    fn std_call(&mut self, name: &str, args: &[O]) -> O {
        let id = self.std_fn(name);
        let ret = self.sigs[id as usize].ret;
        let d = self.t.scalar(ret).map(|t| self.v(t));
        self.ins(I::Call(d, id, args.to_vec()));
        if ret == NEVER {
            self.dead();
        }
        d.map_or(O::C(0), O::V)
    }

    fn begin(&mut self, file: u32, gen: Rc<Vec<(Sym, Ty)>>, ret: Ty) {
        self.fb = Fb { file, gen, ret, ..Fb::default() };
        let b = self.block();
        self.fb.live[b as usize] = true;
        self.switch(b);
        self.fb.f.ret = self.t.scalar(ret);
        self.fb.f.noreturn = ret == NEVER;
        if self.fb.f.ret.is_none() && ret != UNIT && ret != NEVER {
            let l = self.t.layout(ret);
            let p = self.param(T::I64, PAttr::Excl(l.size, l.align));
            self.fb.sret = Some(Addr::v(p));
        }
        self.fb.scopes.push(Scope::default());
    }
    fn param(&mut self, t: T, a: PAttr) -> V {
        let p = self.v(t);
        self.fb.f.params.push((p, a));
        p
    }
    fn finish(&mut self, id: u32) {
        let mut f = std::mem::take(&mut self.fb.f);
        f.name = std::mem::take(&mut self.m.funcs[id as usize].name);
        f.lib = self.is_std[self.fb.file as usize];
        f.gives = Some(self.fb.ret).filter(|_| f.ret.is_some() && self.m.vars);
        tidy(&mut f);
        self.m.funcs[id as usize] = f;
    }

    fn fn_body(&mut self, id: u32, d: u32, targs: Vec<Ty>) -> Res<()> {
        let (decl, file) = self.t.fns[d as usize].clone();
        let sig = self.sigs[id as usize].clone();
        let gen = Rc::new(decl.generics.iter().copied().zip(targs).collect::<Vec<_>>());
        self.begin(file, gen, sig.ret);
        self.place_at(decl.pos);
        let list: Vec<(Pos, Sym, Mode)> = decl.params.iter().map(|p| (p.pos, p.name, p.mode)).collect();
        self.take_params(&list, &sig.ptys);
        let read;
        let body = match decl.later {
            Some(at) => {
                if !self.bodies.contains_key(&d) {
                    self.bodies.insert(d, Rc::new(crate::parse::body(at, &self.library[file as usize], file)?));
                }
                read = self.bodies[&d].clone();
                &*read
            }
            // An `impl` leaves this function of its interface out, which is reported already.
            None if decl.body.is_none() && !self.t.errs.is_empty() => return Ok(()),
            None => decl.body.as_ref().unwrap(),
        };
        self.whole_body(body, &format!("`{}`", decl.name))?;
        self.finish(id);
        Ok(())
    }
    /// How a parameter is passed, for the optimizer.
    fn attr(&mut self, m: Mode, ty: Ty) -> PAttr {
        let l = self.t.layout(ty);
        match (self.t.scalar(ty), m) {
            (Some(_), Mode::Read | Mode::Move) => PAttr::Plain,
            (_, Mode::Read) if matches!(self.t.k(ty), Tk::Str | Tk::List(_)) => PAttr::List,
            (_, Mode::Read) => PAttr::Read(l.size, l.align),
            _ => PAttr::Excl(l.size, l.align),
        }
    }
    fn take_params(&mut self, list: &[(Pos, Sym, Mode)], ptys: &[Ty]) {
        let here = self.fb.pos;
        let from = self.fb.f.vars.len();
        for (&(pos, name, mode), &ty) in list.iter().zip(ptys) {
            self.place_at(pos);
            if let Tk::Fn(..) = self.t.k(ty) {
                self.declare(name, ty, Loc::None, false, false);
                continue;
            }
            let a = self.attr(mode, ty);
            let (loc, owned) = match a {
                PAttr::Plain => {
                    let v = self.param(self.t.scalar(ty).unwrap(), a);
                    if mode == Mode::Move {
                        self.fb.changing.insert(v);
                    }
                    (Loc::V(v), true)
                }
                _ => (Loc::M(Addr::v(self.param(T::I64, a))), mode == Mode::Move),
            };
            self.declare(name, ty, loc, mode != Mode::Read, owned);
            if let (Loc::M(a), true) = (loc, owned) {
                self.guard(a, ty);
            }
        }
        self.fb.pos = here;
        self.fb.f.vars[from..].iter_mut().for_each(|v| v.param = true);
    }
    /// The body of a function returning `fb.ret`.
    fn whole_body(&mut self, body: &crate::ast::Block, name: &str) -> Res<()> {
        let ret = self.fb.ret;
        if ret == UNIT || ret == NEVER {
            self.block_ex(body, None, None, true)?;
            if self.fb.reach {
                if ret == NEVER {
                    return err(body.end, "this function is declared to never return, but it can reach its end");
                }
                self.leave(0);
                self.term(Term::Ret(None));
            }
        } else {
            let sret = self.fb.sret;
            let ex = self.block_ex(body, Some(ret), sret, false)?;
            if self.fb.reach {
                if ex.ty == UNIT {
                    return err_help(
                        body.end,
                        format!("{name} must return {}, but can reach its end without a value", self.t.name(ret)),
                        "end the function with a value, or use `return`",
                    );
                }
                self.same(ret, ex.ty, body.tail.as_ref().map_or(body.end, |t| t.pos))?;
                self.leave(0);
                self.term(Term::Ret(if let Val::S(o) = ex.v { Some(o) } else { None }));
            }
        }
        Ok(())
    }

    /// The function the program starts in: takes argc and argv.
    fn entry(&mut self, tests: Option<Vec<u32>>, need_main: bool) -> Res<u32> {
        let id = self.sigs.len() as u32;
        self.sigs.push(Rc::new(Sig { ptys: vec![], ret: NEVER }));
        self.m.funcs.push(Func { name: "entry".into(), ..Func::default() });
        let mut run = vec![];
        let testing = tests.is_some();
        if let Some(t) = tests {
            for d in t {
                run.push(self.instance(d, vec![], vec![])?);
            }
        } else {
            match self.t.scopes[self.main_file as usize].get(&sym("main")).copied() {
                Some(Def::Fn(d)) => {
                    let decl = self.t.fns[d as usize].0.clone();
                    if !decl.params.is_empty() || !decl.generics.is_empty() || !matches!(decl.ret.k, TyK::Unit) {
                        return err_help(decl.pos, "`main` takes no parameters and returns nothing", "read arguments with `args()` from \"std/io\"");
                    }
                    run.push(self.instance(d, vec![], vec![])?);
                }
                _ if need_main => {
                    return err_help(Pos { file: self.main_file, line: 1, col: 1 }, "the program has no `main` function", "add `fn main() { }`")
                }
                _ => {}
            }
        }
        self.begin(0, Rc::default(), NEVER);
        let (argc, argv) = (self.param(T::I64, PAttr::Plain), self.param(T::I64, PAttr::Plain));
        let which = self.std_call("__start", &[O::V(argc), O::V(argv)]);
        for (i, f) in run.into_iter().enumerate() {
            if !testing {
                self.ins(I::Call(None, f, vec![]));
                continue;
            }
            let c = self.cmp(Cc::Eq, T::I64, which, O::C(i as i64));
            let (y, n) = (self.block(), self.block());
            self.term(Term::Br(c, y, n));
            self.switch(y);
            if self.bench {
                self.measure(f);
            } else {
                self.ins(I::Call(None, f, vec![]));
            }
            self.term(Term::Jmp(n));
            self.switch(n);
        }
        if self.check_memory {
            self.std_call("__leaks", &[]);
        }
        self.std_call("exit", &[O::C(0)]);
        self.finish(id);
        Ok(id)
    }

    /// Runs `f` as often as `__bench_next` says, until that is 0 times.
    fn measure(&mut self, f: u32) {
        let (next, again, one, end) = (self.block(), self.block(), self.block(), self.block());
        let left = self.v(T::I64);
        self.term(Term::Jmp(next));
        self.switch(next);
        let n = self.std_call("__bench_next", &[]);
        self.ins(I::Mov(left, n));
        self.term(Term::Jmp(again));
        self.switch(again);
        let c = self.cmp(Cc::Eq, T::I64, n, O::C(0));
        self.term(Term::Br(c, end, one));
        self.switch(one);
        self.fb.depth += 1;
        self.ins(I::Call(None, f, vec![]));
        self.ins(I::Bin(Op::Sub, left, O::V(left), O::C(1)));
        let c = self.cmp(Cc::Eq, T::I64, O::V(left), O::C(0));
        self.term(Term::Br(c, next, one));
        self.fb.depth -= 1;
        self.switch(end);
    }

    // ---- emitting ----

    fn v(&mut self, t: T) -> V {
        self.fb.f.vt.push(t);
        self.fb.f.vt.len() as V - 1
    }
    fn ins(&mut self, i: I) {
        let b = &mut self.fb.f.blocks[self.fb.cur as usize];
        let p = self.fb.pos;
        if b.at.last().is_none_or(|l| (l.1.line, l.1.file) != (p.line, p.file)) {
            b.at.push((b.ins.len() as u32, p));
        }
        b.ins.push(i);
    }
    fn block(&mut self) -> B {
        self.fb.f.blocks.push(crate::ir::Block { ins: vec![], at: vec![], term: Term::None, depth: self.fb.depth, cold: false });
        self.fb.live.push(false);
        self.fb.f.blocks.len() as B - 1
    }
    /// Continues in `b`, which counts as reachable if something reachable jumps to it.
    fn switch(&mut self, b: B) {
        self.fb.cur = b;
        self.fb.reach = self.fb.live[b as usize];
        self.fb.f.blocks[b as usize].depth = self.fb.depth;
        self.fb.f.order.push(b);
    }
    fn term(&mut self, t: Term) {
        let c = self.fb.cur as usize;
        if matches!(self.fb.f.blocks[c].term, Term::None) {
            if self.fb.reach {
                for s in succs(&t).into_iter().flatten() {
                    self.fb.live[s as usize] = true;
                }
            }
            self.fb.f.blocks[c].term = t;
        }
    }
    /// Code after this point cannot run. It is still checked, then discarded.
    fn dead(&mut self) {
        self.term(Term::Unreachable);
        let b = self.block();
        self.switch(b);
    }
    fn slot_of(&mut self, size: u32, align: u32) -> Addr {
        self.fb.f.slots.push((size, align));
        Addr { base: Base::Slot(self.fb.f.slots.len() as u32 - 1), idx: None, off: 0 }
    }
    fn slot(&mut self, t: Ty) -> Addr {
        let l = self.t.layout(t);
        self.slot_of(l.size, l.align)
    }
    fn lea(&mut self, a: Addr) -> O {
        if let Addr { base: Base::V(v), idx: None, off: 0 } = a {
            return O::V(v);
        }
        let d = self.v(T::I64);
        self.ins(I::Lea(d, a));
        O::V(d)
    }
    fn load(&mut self, t: T, a: Addr) -> O {
        let d = self.v(t);
        self.ins(I::Load(d, a));
        O::V(d)
    }
    fn load_ty(&mut self, ty: Ty, a: Addr) -> Val {
        match self.t.scalar(ty) {
            Some(t) => Val::S(self.load(t, a)),
            None => Val::M(a, false),
        }
    }
    /// Address of these bytes in read-only memory, followed by a zero byte.
    fn data_pos(&mut self, b: &[u8]) -> u32 {
        if let Some(o) = self.data_at.get(b) {
            return *o;
        }
        let o = self.m.data.len() as u32;
        self.m.data.extend_from_slice(b);
        self.m.data.push(0);
        // With the zero.
        self.m.texts.push((o, b.len() as u32 + 1));
        self.data_at.insert(b.to_vec(), o);
        o
    }
    fn data(&mut self, b: &[u8]) -> O {
        let off = self.data_pos(b);
        let d = self.v(T::I64);
        self.ins(I::Data(d, off));
        O::V(d)
    }
    fn bin(&mut self, op: Op, t: T, a: O, b: O) -> O {
        if let (O::C(x), O::C(y), T::I64) = (a, b, t) {
            let r = match op {
                Op::Add => Some(x.wrapping_add(y)),
                Op::Sub => Some(x.wrapping_sub(y)),
                Op::Mul => Some(x.wrapping_mul(y)),
                Op::And => Some(x & y),
                Op::Or => Some(x | y),
                Op::Xor => Some(x ^ y),
                Op::Shl => Some(x.wrapping_shl(y as u32)),
                _ => None,
            };
            if let Some(r) = r {
                return O::C(r);
            }
        }
        match (op, b) {
            (Op::Add | Op::Sub | Op::Shl, O::C(0)) | (Op::Mul, O::C(1)) => return a,
            _ => {}
        }
        let d = self.v(t);
        self.ins(I::Bin(op, d, a, b));
        O::V(d)
    }
    fn cmp(&mut self, c: Cc, t: T, a: O, b: O) -> V {
        let d = self.v(T::I8);
        self.ins(I::Cmp(c, t, d, a, b));
        d
    }
    fn reg(&mut self, t: T, o: O) -> V {
        if let O::V(v) = o {
            return v;
        }
        let d = self.v(t);
        self.ins(I::Mov(d, o));
        d
    }
    /// Copies the operand if its register could change before it is used.
    fn snap(&mut self, o: O) -> O {
        match o {
            O::V(v) if self.fb.changing.contains(&v) => {
                let d = self.v(self.fb.f.vt[v as usize]);
                self.ins(I::Mov(d, o));
                O::V(d)
            }
            _ => o,
        }
    }
    /// Emits a loop with a position from 0 up to `n`.
    fn counted(&mut self, n: O, f: impl FnOnce(&mut Self, V) -> Res<()>) -> Res<()> {
        let i = self.v(T::I64);
        self.ins(I::Mov(i, O::C(0)));
        let c = self.cmp(Cc::Slt, T::I64, O::V(i), n);
        let (body, end) = (self.block(), self.block());
        self.term(Term::Br(c, body, end));
        self.fb.depth += 1;
        self.switch(body);
        f(self, i)?;
        self.ins(I::Bin(Op::Add, i, O::V(i), O::C(1)));
        let c = self.cmp(Cc::Slt, T::I64, O::V(i), n);
        self.term(Term::Br(c, body, end));
        self.fb.depth -= 1;
        self.switch(end);
        Ok(())
    }
    /// Emits `f` only when `c` is not zero.
    fn when(&mut self, c: V, f: impl FnOnce(&mut Self) -> Res<()>) -> Res<()> {
        let (y, n) = (self.block(), self.block());
        self.term(Term::Br(c, y, n));
        self.switch(y);
        f(self)?;
        self.term(Term::Jmp(n));
        self.switch(n);
        Ok(())
    }
    /// Runs `f`, which never returns, in a rarely executed block when `bad` is true.
    fn cold_if(&mut self, bad: V, f: impl FnOnce(&mut Self) -> Res<()>) -> Res<()> {
        let (c, ok) = (self.block(), self.block());
        self.term(Term::Br(bad, c, ok));
        self.switch(c);
        self.fb.f.blocks[c as usize].cold = true;
        f(self)?;
        self.term(Term::Unreachable);
        self.switch(ok);
        Ok(())
    }
    fn loc_args(&mut self, pos: Pos) -> [O; 2] {
        let s = format!("{}:{}:{}", self.files[pos.file as usize], pos.line, pos.col);
        [self.data(s.as_bytes()), O::C(s.len() as i64)]
    }
    fn panic(&mut self, pos: Pos, msg: &str) {
        let [a, b] = self.loc_args(pos);
        let m = self.data(msg.as_bytes());
        self.std_call("__panic", &[a, b, m, O::C(msg.len() as i64), O::C(0)]);
    }
    fn check_index(&mut self, i: O, n: O, pos: Pos) -> Res<()> {
        if let (O::C(i), O::C(n)) = (i, n) {
            if i >= 0 && i < n {
                return Ok(());
            }
            return err(pos, format!("index {i} is outside this array of {n} items"));
        }
        let bad = self.cmp(Cc::Uge, T::I64, i, n);
        self.cold_if(bad, |s| {
            let [a, b] = s.loc_args(pos);
            s.std_call("__panic_index", &[a, b, i, n, O::C(0)]);
            Ok(())
        })
    }

    // ---- scopes, variables, freeing ----

    fn declare(&mut self, name: Sym, ty: Ty, loc: Loc, mutable: bool, owned: bool) {
        let pos = self.fb.pos;
        self.fb.vars.push(Var { name, ty, loc, mutable, owned, cap: None, pos });
        self.note(pos, name, ty, Some(pos));
        self.fb.names.push((name, self.fb.vars.len() - 1));
        self.show(name, ty, loc);
    }
    /// Tells the language server what is known about a variable or field.
    fn note(&mut self, at: Pos, name: Sym, ty: Ty, def: Option<Pos>) {
        let Some(all) = self.t.notes.clone() else { return };
        let mut inner = ty;
        while let Tk::Boxed(t) = *self.t.k(inner) {
            inner = t;
        }
        let text = self.t.name(ty);
        if self.t.has_fields(inner) && !all.borrow().fields.contains_key(&text) {
            let list = self.t.fields(inner).list.iter().map(|f| (f.0.str().to_string(), self.t.name(f.1))).collect();
            all.borrow_mut().fields.insert(text.clone(), list);
        }
        self.t.note(at, name, format!("{name}: {text}"), def);
    }
    fn find(&self, n: Sym) -> Option<usize> {
        let v = self.fb.names.iter().rev().find(|x| x.0 == n)?.1;
        if let Some(c) = self.fb.vars[v].cap {
            self.fb.caps[c].used.set(true);
        }
        Some(v)
    }
    fn push_scope(&mut self) {
        let names = self.fb.names.len();
        self.fb.scopes.push(Scope { drops: vec![], names });
        self.mark(Mark::Open);
    }
    fn pop_scope(&mut self) {
        self.leave(self.fb.scopes.len() - 1);
        self.close_scope();
    }
    fn close_scope(&mut self) {
        let s = self.fb.scopes.pop().unwrap();
        self.fb.names.truncate(s.names);
        self.mark(Mark::Close);
    }
    /// Frees what scopes `from..` hold, without closing them.
    fn leave(&mut self, from: usize) {
        if !self.fb.reach {
            return;
        }
        for i in (from..self.fb.scopes.len()).rev() {
            for j in (0..self.fb.scopes[i].drops.len()).rev() {
                let (_, a, t) = self.fb.scopes[i].drops[j];
                self.drop_at(a, t);
            }
        }
    }
    /// Frees the value when the current scope ends, unless `unguard` comes first.
    fn guard(&mut self, a: Addr, ty: Ty) -> Option<u32> {
        if self.t.layout(ty).copy {
            return None;
        }
        self.fb.next_drop += 1;
        let id = self.fb.next_drop;
        self.fb.scopes.last_mut().unwrap().drops.push((id, a, ty));
        Some(id)
    }
    fn unguard(&mut self, id: Option<u32>) {
        if let Some(id) = id {
            for s in &mut self.fb.scopes {
                s.drops.retain(|d| d.0 != id);
            }
        }
    }
    fn guard_val(&mut self, ex: Ex) -> Option<u32> {
        match ex.v {
            Val::M(a, true) => self.guard(a, ex.ty),
            _ => None,
        }
    }
    /// Keeps a fresh value alive until the statement ends; returns its address.
    fn hold(&mut self, ex: Ex) -> Addr {
        self.guard_val(ex);
        match ex.v {
            Val::M(a, _) => a,
            Val::S(_) => {
                let a = self.slot(ex.ty);
                self.put(a, ex.ty, ex.v);
                a
            }
            Val::None => self.slot_of(1, 1),
        }
    }
    fn drop_at(&mut self, a: Addr, ty: Ty) {
        if self.t.layout(ty).copy {
            return;
        }
        let plain_items = self.elem(ty).is_some_and(|e| self.t.layout(e).copy) && !matches!(self.t.k(ty), Tk::Array(..) | Tk::Lanes(..));
        if !plain_items {
            let p = self.lea(a);
            let g = self.glue(Glue::Drop, ty);
            self.ins(I::Call(None, g, vec![p]));
            return;
        }
        self.free_storage(a, ty);
    }
    fn free_storage(&mut self, a: Addr, list: Ty) {
        let size = self.item_size(list) as i64;
        let cap = self.load(T::I64, a.plus(16));
        let has = self.cmp(Cc::Ne, T::I64, cap, O::C(0));
        let _ = self.when(has, |s| {
            let p = s.load(T::I64, a);
            let bytes = s.bin(Op::Mul, T::I64, cap, O::C(size));
            s.std_call("__free", &[p, bytes]);
            Ok(())
        });
    }
    /// Bytes one item takes in a list's storage.
    fn item_size(&mut self, list: Ty) -> u32 {
        match *self.t.k(list) {
            Tk::List(e) | Tk::Array(e, _) | Tk::Lanes(e, _) => self.t.layout(e).size,
            Tk::Soa(e) => self.soa_sizes(e).iter().sum(),
            _ => 1,
        }
    }
    fn soa_sizes(&mut self, st: Ty) -> Vec<u32> {
        self.t.fields(st).list.iter().map(|f| self.t.scalar(f.1).unwrap().size()).collect()
    }
    fn elem(&self, list: Ty) -> Option<Ty> {
        match *self.t.k(list) {
            Tk::Str => Some(U8),
            Tk::List(e) | Tk::Soa(e) | Tk::Array(e, _) | Tk::Lanes(e, _) => Some(e),
            _ => None,
        }
    }

    fn same(&self, want: Ty, got: Ty, pos: Pos) -> Res<()> {
        if want == got || got == NEVER {
            return Ok(());
        }
        let (w, g) = (self.t.name(want), self.t.name(got));
        let num = |t| matches!(self.t.k(t), Tk::Int(..) | Tk::Float(_));
        let m = format!("expected {w}, found {g}");
        if num(want) && num(got) {
            return err_help(pos, m, format!("convert it with `as {w}`"));
        }
        err(pos, m)
    }
    fn lock(&mut self, root: Option<Root>, mutable: bool) {
        if let Some(r) = root {
            self.fb.locks.push((r, mutable));
        }
    }
    /// The variable and fields of a place like `a.b.c`.
    fn path(&self, e: &Expr) -> Option<Root> {
        match &e.k {
            ExprK::Name(n, _) => Some((self.find(*n)?, vec![])),
            ExprK::Field(b, f) => {
                let mut p = self.path(b)?;
                p.1.push(*f);
                Some(p)
            }
            _ => None,
        }
    }
    fn show_path(&self, v: usize, path: &[Sym]) -> String {
        path.iter().fold(self.fb.vars[v].name.str().to_string(), |s, f| s + "." + f.str())
    }
    /// Is this place still full, and free to be used this way?
    fn check_use(&self, e: &Expr, write: bool) -> Res<()> {
        let Some((v, path)) = self.root(e) else { return Ok(()) };
        let mut inner = e;
        let full = loop {
            if let Some(p) = self.path(inner) {
                break p.1;
            }
            inner = match &inner.k {
                ExprK::Field(b, _) | ExprK::Index(b, _) => b,
                ExprK::Call(_, a) => &a[0].e,
                _ => return Ok(()),
            };
        };
        // Moving `a.b` empties `a` and `a.b.c`, but not `a.d`.
        if let Some(((_, part), p)) = self.fb.moved.iter().find(|((w, m), _)| *w == v && (m.starts_with(&full) || full.starts_with(m))) {
            return err_help(
                inner.pos,
                format!("`{}` was moved on line {} and is empty now", self.show_path(v, part), p.line),
                "give away `copy(...)` there instead, or assign it a new value first",
            );
        }
        self.unlocked(v, &path, write, inner.pos)
    }
    /// Two places overlap unless they part ways at a field.
    fn unlocked(&self, v: usize, path: &[Sym], write: bool, pos: Pos) -> Res<()> {
        let lock = self.fb.locks.iter().find(|((w, p), m)| *w == v && (*m || write) && (p.starts_with(path) || path.starts_with(p)));
        match lock {
            Some(((_, p), true)) => err_help(
                pos,
                format!("`{}` is in use as `mut` here, so nothing else may touch it", self.show_path(v, p)),
                "read what you need into a variable first",
            ),
            Some(((_, p), _)) => err_help(
                pos,
                format!("`{}` cannot change while something is still reading it", self.show_path(v, p)),
                "loop over positions with `for i in 0..len(...)`, or copy what you need first",
            ),
            None => Ok(()),
        }
    }

    // ---- places: things that have an address ----

    fn is_place(&self, e: &Expr) -> bool {
        match &e.k {
            ExprK::Name(n, _) => self.find(*n).is_some_and(|v| !matches!(self.t.k(self.fb.vars[v].ty), Tk::Fn(..))),
            ExprK::Field(b, _) | ExprK::Index(b, _) => self.is_place(b),
            ExprK::Call(c, a) => {
                self.deref(e).is_some() || (self.is_std[self.fb.file as usize] && matches!(&c.k, ExprK::Name(n, _) if n.str() == "__at") && self.is_place(&a[0].e))
            }
            _ => false,
        }
    }
    /// `__deref::<T>(p)`: library code's way to use the T at an address, or with a second
    /// number the i-th from there.
    fn deref<'a>(&self, e: &'a Expr) -> Option<(&'a TyE, &'a Expr)> {
        match &e.k {
            ExprK::Call(c, a) if self.is_std[self.fb.file as usize] => match &c.k {
                ExprK::Name(n, t) if n.str() == "__deref" => Some((&t[0], &a[0].e)),
                _ => None,
            },
            _ => None,
        }
    }
    /// The variable a place or slice belongs to.
    fn root(&self, e: &Expr) -> Option<Root> {
        match &e.k {
            ExprK::Name(n, _) => Some((self.find(*n)?, vec![])),
            ExprK::Field(b, f) => {
                let mut r = self.root(b)?;
                r.1.push(*f);
                Some(r)
            }
            ExprK::Index(b, _) | ExprK::Slice(b, ..) => self.root(b),
            ExprK::Call(_, a) if self.is_place(e) && self.deref(e).is_none() => self.root(&a[0].e),
            _ => None,
        }
    }
    /// The type of a place or slice, without emitting code.
    fn peek(&mut self, e: &Expr) -> Option<Ty> {
        match &e.k {
            ExprK::Name(n, _) => match self.find(*n) {
                Some(v) => Some(self.fb.vars[v].ty),
                None => {
                    let Ok(Some(Def::Const(c))) = self.t.lookup(self.fb.file, *n, e.pos) else { return None };
                    let (d, file) = self.t.consts[c as usize].clone();
                    self.t.resolve(&d.ty, &Env { file, gen: Rc::default() }).ok()
                }
            },
            ExprK::Field(b, f) => {
                let t = self.peek(b)?;
                let t = self.unboxed(t);
                if !self.t.has_fields(t) {
                    return None;
                }
                self.t.fields(t).list.iter().find(|x| x.0 == *f).map(|x| x.1)
            }
            ExprK::Index(b, _) => {
                let t = self.peek(b)?;
                self.elem(self.unboxed(t))
            }
            ExprK::Call(_, a) if self.is_place(e) => {
                if let Some((t, _)) = self.deref(e) {
                    return self.ty(t).ok();
                }
                let t = self.peek(&a[0].e)?;
                self.elem(t)
            }
            ExprK::Call(c, _) if self.is_view(e) => {
                let ExprK::Name(_, t) = &c.k else { return None };
                let t = self.ty(t.first()?).ok()?;
                Some(self.t.id(Tk::List(t)))
            }
            ExprK::Slice(b, ..) => {
                let t = self.peek(b)?;
                let t = self.unboxed(t);
                Some(match *self.t.k(t) {
                    Tk::Array(e, _) | Tk::Lanes(e, _) => self.t.id(Tk::List(e)),
                    _ => t,
                })
            }
            _ => None,
        }
    }
    /// Part of a list that stays where it is: a slice, or the unsafe `view`.
    fn is_view(&self, e: &Expr) -> bool {
        match &e.k {
            ExprK::Slice(..) => true,
            ExprK::Call(c, _) => matches!(&c.k, ExprK::Name(n, _) if n.str() == "view" && self.fb.raw && matches!(self.t.lookup(self.fb.file, *n, e.pos), Ok(None))),
            _ => false,
        }
    }
    fn place(&mut self, e: &Expr, write: bool) -> Res<Place> {
        self.positions(e, false)?;
        let p = self.place_in(e, write)?;
        // Checked last: positions inside `e` are worked out before `e` is used.
        self.check_use(e, write)?;
        Ok(p)
    }
    /// Works out the positions in a place from left to right. The place itself is looked up
    /// after that, so that they cannot disturb it. `all` if other things are worked out in
    /// between; otherwise there is nothing to do if nobody could notice the order.
    pub(super) fn positions(&mut self, e: &Expr, all: bool) -> Res<()> {
        let mut parts = vec![];
        let mut at = e;
        let base = loop {
            match &at.k {
                ExprK::Field(b, _) => at = b,
                ExprK::Index(b, i) => {
                    parts.push(&**i);
                    at = b;
                }
                ExprK::Slice(b, from, to) => {
                    parts.extend(to.iter().chain(from).map(|x| &**x));
                    at = b;
                }
                ExprK::Call(_, a) if self.is_place(at) && self.deref(at).is_none() => {
                    parts.push(&a[1].e);
                    at = &a[0].e;
                }
                ExprK::Call(..) if !self.is_place(at) && !self.is_view(at) => break Some(at),
                _ => break None,
            }
        };
        if parts.is_empty() || !all && (parts.len() + base.iter().len() < 2 || base.is_none() && parts.iter().all(|p| plain(p))) {
            return Ok(());
        }
        if parts.iter().any(|p| self.fb.ready.iter().any(|r| std::ptr::eq(r.0, *p))) {
            return Ok(());
        }
        if let Some(b) = base {
            let p = self.place_in(b, false)?;
            self.fb.ready_base.push((b, p));
        }
        for p in parts.into_iter().rev() {
            let o = self.index(p)?;
            self.fb.ready.push((p, o));
        }
        Ok(())
    }
    /// A position, unless `positions` has worked it out already.
    fn position(&mut self, e: &Expr) -> Res<O> {
        match self.fb.ready.iter().position(|r| std::ptr::eq(r.0, e)) {
            Some(i) => Ok(self.fb.ready.swap_remove(i).1),
            None => self.index(e),
        }
    }
    fn place_in(&mut self, e: &Expr, write: bool) -> Res<Place> {
        if let Some(i) = self.fb.ready_base.iter().position(|r| std::ptr::eq(r.0, e)) {
            return Ok(self.fb.ready_base.swap_remove(i).1);
        }
        match &e.k {
            ExprK::Name(n, _) if self.is_place(e) => {
                let v = self.find(*n).unwrap();
                let var = &self.fb.vars[v];
                if let (true, Some(c)) = (write && var.mutable, var.cap) {
                    self.fb.caps[c].wrote = true;
                }
                if write && !var.mutable {
                    if self.fb.stored && var.cap.is_some() {
                        return err_help(
                            e.pos,
                            format!("`{n}` cannot be changed here: a function that is kept owns what it uses, and that stays as it was"),
                            "pass the value as a `mut` parameter, or put it in a `Shared` from \"std/thread\"",
                        );
                    }
                    return err_help(
                        e.pos,
                        format!("`{n}` cannot be changed"),
                        format!("declare it with `var {n}`, or write `mut {n}` if it is a parameter or loop variable"),
                    );
                }
                let (ty, loc, pos) = (var.ty, var.loc, var.pos);
                self.note(e.pos, *n, ty, Some(pos));
                Ok(Place { ty, loc, root: Some((v, vec![])) })
            }
            ExprK::Field(b, f) if self.is_place(b) || !write => {
                let one_item = std::mem::take(&mut self.fb.one_item);
                let p = self.place_in(b, write)?;
                let mut p = self.open_place(p);
                if write && !(one_item && f.str() == "vals") {
                    self.not_sealed(p.ty, &format!("`{f}` cannot be changed here"), e.pos)?;
                }
                if !self.t.has_fields(p.ty) {
                    return err(e.pos, format!("{} has no field `{f}`", self.t.name(p.ty)));
                }
                if self.t.is_union(p.ty) && !self.fb.raw {
                    let m = format!("only `unsafe {{ }}` can use the fields of the union {}", self.t.name(p.ty));
                    return err_help(e.pos, m, "nothing records which field was stored last");
                }
                self.fb.f.raw |= self.t.is_union(p.ty);
                let fields = self.t.fields(p.ty);
                let Some(i) = fields.list.iter().position(|x| x.0 == *f) else {
                    let all = fields.list.iter().map(|f| f.0.str()).collect::<Vec<_>>().join(", ");
                    return err_help(e.pos, format!("{} has no field `{f}`", self.t.name(p.ty)), format!("it has: {all}"));
                };
                let loc = match p.loc {
                    Loc::M(a) => Loc::M(a.plus(fields.list[i].2)),
                    Loc::Soa(d, cap, idx) => Loc::M(self.soa_field(p.ty, i, d, cap, idx)),
                    _ => unreachable!(),
                };
                if let Some(r) = &mut p.root {
                    r.1.push(*f);
                }
                let def = match *self.t.k(p.ty) {
                    Tk::Struct(d, _) => Some(self.t.structs[d as usize].0.pos),
                    _ => None,
                };
                self.note(e.pos, *f, fields.list[i].1, def);
                Ok(Place { ty: fields.list[i].1, loc, root: p.root })
            }
            ExprK::Index(b, i) if self.is_place(b) || !write => {
                // The position first: working it out must not disturb the list.
                let i = self.position(i)?;
                self.fb.one_item = matches!(b.k, ExprK::Field(..));
                let p = self.place_in(b, write)?;
                let p = self.open_place(p);
                self.item(p, i, Some(e.pos))
            }
            ExprK::Call(_, a) if self.is_place(e) => {
                if let Some((t, p)) = self.deref(e) {
                    let ty = self.ty(t)?;
                    let at = self.nth(p, a.get(1).map(|a| &a.e), ty)?;
                    return Ok(Place { ty, loc: Loc::M(at), root: None });
                }
                let i = self.position(&a[1].e)?;
                let p = self.place_in(&a[0].e, write)?;
                self.item(p, i, None)
            }
            _ => {
                if write {
                    return err_help(e.pos, "only variables and parts of them can be changed", "store the value with `var` first");
                }
                self.fb.brief = matches!(e.k, ExprK::List(_));
                let ex = self.eval(e, None, None)?;
                if ex.v == Val::None {
                    return err(e.pos, "expected a value here");
                }
                Ok(Place { ty: ex.ty, loc: Loc::M(self.hold(ex)), root: None })
            }
        }
    }
    /// Library types whose functions count on what the fields hold: with other values there,
    /// they would use memory that is not theirs. So only the library changes those.
    fn not_sealed(&self, ty: Ty, what: &str, pos: Pos) -> Res<()> {
        const SEALED: [&str; 8] = ["Map", "Set", "Queue", "Heap", "Sorted", "Regex", "Zipper", "Unzipper"];
        let Tk::Struct(d, _) = *self.t.k(ty) else { return Ok(()) };
        let (d, file) = &self.t.structs[d as usize];
        let sealed = d.drop.is_some() || SEALED.contains(&d.name.str());
        if !sealed || !self.is_std[*file as usize] || self.is_std[self.fb.file as usize] {
            return Ok(());
        }
        err_help(pos, format!("{what}: only the library knows how the parts of a {} belong together", d.name), "use the functions of the library file it comes from")
    }
    /// A position: any integer type, widened to 64 bits.
    fn index(&mut self, e: &Expr) -> Res<O> {
        let ex = self.eval(e, None, None)?;
        let ex = self.open(ex);
        match (self.t.k(ex.ty).clone(), ex.v) {
            (Tk::Int(_, s), Val::S(o)) => {
                let o = self.snap(o);
                let to = if s { I64 } else { U64 };
                self.cast(ex.ty, to, o, e.pos)
            }
            _ => err(e.pos, format!("expected an integer here, found {}", self.t.name(ex.ty))),
        }
    }
    /// One item of a list. `check` is the place to blame when out of range.
    fn item(&mut self, p: Place, i: O, check: Option<Pos>) -> Res<Place> {
        let (Some(ty), Loc::M(a)) = (self.elem(p.ty), p.loc) else {
            return err(check.unwrap_or_default(), format!("{} cannot be indexed", self.t.name(p.ty)));
        };
        let size = self.t.layout(ty).size;
        if let Tk::Array(_, n) | Tk::Lanes(_, n) = *self.t.k(p.ty) {
            if let Some(pos) = check {
                self.check_index(i, O::C(n as i64), pos)?;
            }
            return Ok(Place { ty, loc: Loc::M(self.offset(a, i, size)), root: p.root });
        }
        if let Some(pos) = check {
            let n = self.load(T::I64, a.plus(8));
            self.check_index(i, n, pos)?;
        }
        let d = self.load(T::I64, a);
        let d = self.reg(T::I64, d);
        let loc = if let Tk::Soa(_) = self.t.k(p.ty) {
            let cap = self.load(T::I64, a.plus(16));
            Loc::Soa(d, self.reg(T::I64, cap), i)
        } else {
            Loc::M(self.offset(Addr::v(d), i, size))
        };
        Ok(Place { ty, loc, root: p.root })
    }
    /// The address `p`, or that of the i-th `ty` from there.
    fn nth(&mut self, p: &Expr, i: Option<&Expr>, ty: Ty) -> Res<Addr> {
        let p = self.index(p)?;
        let at = Addr::v(self.reg(T::I64, p));
        let Some(i) = i else { return Ok(at) };
        let i = self.index(i)?;
        let size = self.t.layout(ty).size;
        Ok(self.offset(at, i, size))
    }
    fn offset(&mut self, a: Addr, i: O, size: u32) -> Addr {
        if let O::C(c) = i {
            if c.unsigned_abs() < 1 << 30 && (c.unsigned_abs() * size as u64) < 1 << 30 {
                return a.plus((c * size as i64) as u32);
            }
        }
        let a = if a.idx.is_some() {
            let b = self.lea(a);
            Addr::v(self.reg(T::I64, b))
        } else {
            a
        };
        let direct = matches!(size, 1 | 2 | 4 | 8);
        let i = if direct { i } else { self.bin(Op::Mul, T::I64, i, O::C(size as i64)) };
        Addr { idx: Some((self.reg(T::I64, i), if direct { size as u8 } else { 1 })), ..a }
    }
    /// `soa` storage is one block: all of field 0, then all of field 1, and so on.
    fn soa_field(&mut self, st: Ty, f: usize, d: V, cap: V, i: O) -> Addr {
        let sizes = self.soa_sizes(st);
        let before: u32 = sizes[..f].iter().sum();
        let base = if before == 0 {
            d
        } else {
            let skip = self.bin(Op::Mul, T::I64, O::V(cap), O::C(before as i64));
            let b = self.bin(Op::Add, T::I64, O::V(d), skip);
            self.reg(T::I64, b)
        };
        self.offset(Addr::v(base), i, sizes[f])
    }
    fn read(&mut self, p: &Place) -> Ex {
        let v = match p.loc {
            Loc::None => Val::None,
            Loc::V(v) => Val::S(O::V(v)),
            Loc::M(a) => self.load_ty(p.ty, a),
            Loc::Soa(d, cap, i) => {
                let out = self.slot(p.ty);
                for (k, f) in self.t.fields(p.ty).list.iter().enumerate() {
                    let a = self.soa_field(p.ty, k, d, cap, i);
                    let v = self.load_ty(f.1, a);
                    self.put(out.plus(f.2), f.1, v);
                }
                Val::M(out, true)
            }
        };
        Ex { ty: p.ty, v }
    }
    /// Stores without freeing what was there.
    fn write(&mut self, p: &Place, v: Val) {
        match (p.loc, v) {
            (Loc::V(d), Val::S(o)) => self.ins(I::Mov(d, o)),
            (Loc::M(a), v) => self.put(a, p.ty, v),
            (Loc::Soa(d, cap, i), Val::M(s, _)) => {
                for (k, f) in self.t.fields(p.ty).list.iter().enumerate() {
                    let v = self.load_ty(f.1, s.plus(f.2));
                    let a = self.soa_field(p.ty, k, d, cap, i);
                    self.put(a, f.1, v);
                }
            }
            _ => {}
        }
    }
    fn put(&mut self, a: Addr, ty: Ty, v: Val) {
        match v {
            Val::S(o) => {
                let t = self.t.scalar(ty).unwrap();
                self.ins(I::Store(t, a, o));
            }
            Val::M(s, _) if s != a => {
                let n = self.t.layout(ty).size;
                self.ins(I::Copy(a, s, n));
            }
            _ => {}
        }
    }

    // ---- expressions ----

    /// Evaluates to a value the caller owns: a register that will not change,
    /// or fresh memory (at `dst` when given).
    fn own(&mut self, e: &Expr, want: Option<Ty>, dst: Option<Addr>) -> Res<Ex> {
        let (mut hint, mut to) = (want, dst);
        if let Some(w) = want {
            // Each branch puts its own value into its box.
            let branches = matches!(e.k, ExprK::If(..) | ExprK::Match(..) | ExprK::Block(_));
            if matches!(self.t.k(w), Tk::Boxed(_) | Tk::Any(_)) && !branches {
                (hint, to) = (Some(self.unboxed(w)), None);
            } else if to.is_some() && self.t.layout(w).size < 8 {
                // Room for the value, but not for a box it may come in.
                to = None;
            }
        }
        let mut ex = self.eval(e, hint, to)?;
        if let Tk::Fn(..) | Tk::Code(..) = self.t.k(ex.ty) {
            ex = self.fn_value(ex, hint, to, e.pos)?;
        }
        if let Some(w) = want {
            if self.wraps(w, ex.ty) {
                // Plain bytes can be read out of a box that stays as it is.
                if self.unboxed(ex.ty) == w && self.t.layout(w).copy && !matches!(ex.v, Val::M(_, true)) {
                    ex = self.open(ex);
                } else {
                    let own = self.take(e, ex, None)?;
                    ex = self.coerce(own, w, dst, e.pos)?;
                }
            }
            self.same(w, ex.ty, e.pos)?;
        }
        self.take(e, ex, dst)
    }
    /// Makes the value of `e` belong to the caller.
    fn take(&mut self, e: &Expr, ex: Ex, dst: Option<Addr>) -> Res<Ex> {
        let v = match ex.v {
            Val::S(o) => Val::S(self.snap(o)),
            Val::M(a, true) if dst.is_none() || dst == Some(a) => ex.v,
            Val::M(a, fresh) => {
                let to = match dst {
                    Some(d) => d,
                    None => self.slot(ex.ty),
                };
                if !fresh && !self.t.layout(ex.ty).copy {
                    if matches!(&e.k, ExprK::Name(n, _) if self.find(*n).is_none()) {
                        // A constant stays where it is.
                        self.copy_at(to, a, ex.ty);
                        return Ok(Ex { ty: ex.ty, v: Val::M(to, true) });
                    }
                    self.put(to, ex.ty, ex.v);
                    self.move_out(e, a, ex.ty)?;
                } else {
                    self.put(to, ex.ty, ex.v);
                }
                Val::M(to, true)
            }
            Val::None => Val::None,
        };
        Ok(Ex { ty: ex.ty, v })
    }
    fn value(&mut self, e: &Expr, want: Option<Ty>) -> Res<Ex> {
        self.own(e, want, None)
    }
    fn into(&mut self, e: &Expr, ty: Ty, dst: Addr) -> Res<()> {
        let ex = self.own(e, Some(ty), Some(dst))?;
        if let Val::S(_) = ex.v {
            self.put(dst, ty, ex.v);
        }
        Ok(())
    }
    /// The bytes of `e` were just copied elsewhere; make sure only one copy lives.
    fn move_out(&mut self, e: &Expr, a: Addr, ty: Ty) -> Res<()> {
        // A field can be taken from a struct held in a variable; the other
        // fields stay usable and are freed as usual.
        match self.path(e) {
            Some((v, path)) if self.fb.vars[v].owned => {
                self.unlocked(v, &path, true, e.pos)?;
                let mut t = self.fb.vars[v].ty;
                for f in &path {
                    t = self.unboxed(t);
                    if self.t.flag_at(t).is_some() {
                        let m = format!("`{f}` cannot be taken out of {}, which has a clean-up function", self.t.name(t));
                        return err_help(e.pos, m, "use `copy(...)`, or `replace(mut place, new_value)`");
                    }
                    t = self.t.fields(t).list.iter().find(|x| x.0 == *f).unwrap().1;
                }
                let n = self.t.layout(ty).size;
                self.ins(I::Zero(a, n));
                self.fb.moved.insert((v, path), e.pos);
                Ok(())
            }
            Some((v, _)) => {
                let n = self.fb.vars[v].name;
                err_help(
                    e.pos,
                    format!("`{n}` is only borrowed here, so it cannot be given away"),
                    "use `copy(...)`, `replace(mut place, new_value)`, or declare the parameter as `move`",
                )
            }
            None => err_help(
                e.pos,
                format!("this {} belongs to something else, so it cannot be moved out", self.t.name(ty)),
                "use `copy(...)`, or `replace(mut place, new_value)` to take it and leave something behind",
            ),
        }
    }
    fn scalar(&mut self, e: &Expr, want: Option<Ty>) -> Res<(Ty, O)> {
        let ex = self.eval(e, want, None)?;
        let ex = self.open(ex);
        match ex.v {
            Val::S(o) => Ok((ex.ty, o)),
            _ if ex.ty == NEVER => Ok((want.unwrap_or(I64), O::C(0))),
            _ => err(e.pos, format!("expected {}, found {}", want.map_or("a number".into(), |w| self.t.name(w)), self.t.name(ex.ty))),
        }
    }

    fn eval(&mut self, e: &Expr, want: Option<Ty>, dst: Option<Addr>) -> Res<Ex> {
        let old = self.place_at(e.pos);
        let r = self.eval_in(e, want, dst);
        self.fb.pos = old;
        r
    }
    /// Library code counts as nobody's: its source is not on this computer.
    fn place_at(&mut self, p: Pos) -> Pos {
        let p = if self.is_std[p.file as usize] { Pos::default() } else { p };
        std::mem::replace(&mut self.fb.pos, p)
    }
    fn eval_in(&mut self, e: &Expr, want: Option<Ty>, dst: Option<Addr>) -> Res<Ex> {
        let pos = e.pos;
        let s = |ty, o| Ok(Ex { ty, v: Val::S(o) });
        match &e.k {
            ExprK::Unit => Ok(NOTHING),
            ExprK::Bool(b) => s(BOOL, O::C(*b as i64)),
            ExprK::Char(c) => s(U8, O::C(*c as i64)),
            ExprK::Int(v) => self.int_lit(*v, false, want, pos),
            ExprK::Float(f) => self.float_lit(*f, want),
            ExprK::Str(b) => {
                let a = dst.unwrap_or_else(|| self.slot(STR));
                let p = self.data(b);
                self.ins(I::Store(T::I64, a, p));
                self.ins(I::Store(T::I64, a.plus(8), O::C(b.len() as i64)));
                self.ins(I::Store(T::I64, a.plus(16), O::C(0)));
                Ok(Ex { ty: STR, v: Val::M(a, true) })
            }
            ExprK::Interp(parts) => {
                let a = self.slot(STR);
                self.ins(I::Zero(a, 24));
                let g = self.guard(a, STR);
                self.append(a, parts)?;
                self.unguard(g);
                Ok(Ex { ty: STR, v: Val::M(a, true) })
            }
            ExprK::Name(n, targs) => self.name(*n, targs, want, dst, pos),
            ExprK::Field(b, v) => {
                // Shape.Empty
                if let (ExprK::Name(en, _), false) = (&b.k, self.is_place(b)) {
                    if let Some(Def::Enum(d)) = self.t.lookup(self.fb.file, *en, pos)? {
                        return self.qualified(d, *v, &[], want, dst, pos);
                    }
                }
                let p = self.place(e, false)?;
                Ok(self.read(&p))
            }
            ExprK::Index(..) => {
                let p = self.place(e, false)?;
                Ok(self.read(&p))
            }
            ExprK::Slice(b, from, to) => {
                self.positions(e, false)?;
                self.slice(b, from.as_deref(), to.as_deref(), pos)
            }
            ExprK::Move(x) => {
                if self.is_place(x) {
                    self.own(x, want, dst)
                } else {
                    self.eval(x, want, dst)
                }
            }
            ExprK::Un(UnOp::Not, x) => {
                let (ty, o) = match self.own_unary("!", x, want, pos)? {
                    (_, Some(r)) => return Ok(r),
                    (ex, _) if matches!(self.t.k(ex.ty), Tk::Lanes(..)) => return self.lanes_unary(UnOp::Not, ex, pos),
                    (ex, _) => (ex.ty, if let Val::S(o) = ex.v { o } else { O::C(0) }),
                };
                let (t, mask) = match self.t.k(ty) {
                    Tk::Bool => (T::I8, 1),
                    Tk::Int(..) => (self.t.scalar(ty).unwrap(), -1),
                    _ => return err(pos, format!("`!` needs a bool or an integer, found {}", self.t.name(ty))),
                };
                let r = self.bin(Op::Xor, t, o, O::C(mask));
                s(ty, r)
            }
            ExprK::Un(UnOp::Neg, x) => {
                match x.k {
                    ExprK::Int(v) => return self.int_lit(v, true, want, pos),
                    ExprK::Float(f) => return self.float_lit(-f, want),
                    _ => {}
                }
                let (ty, o) = match self.own_unary("-", x, want, pos)? {
                    (_, Some(r)) => return Ok(r),
                    (ex, _) if matches!(self.t.k(ex.ty), Tk::Lanes(..)) => return self.lanes_unary(UnOp::Neg, ex, pos),
                    (ex, _) => (ex.ty, if let Val::S(o) = ex.v { o } else { O::C(0) }),
                };
                match self.t.k(ty) {
                    Tk::Int(_, true) => {
                        let t = self.t.scalar(ty).unwrap();
                        let r = self.bin(Op::Sub, t, O::C(0), o);
                        s(ty, r)
                    }
                    Tk::Float(_) => {
                        let t = self.t.scalar(ty).unwrap();
                        let (d, r) = (self.v(t), self.reg(t, o));
                        self.ins(I::FUn(FUn::Neg, d, r));
                        s(ty, O::V(d))
                    }
                    _ => err(pos, format!("`-` needs a signed number, found {}", self.t.name(ty))),
                }
            }
            ExprK::Bin(op @ (BinOp::And | BinOp::Or), a, b) if self.both_quick(a, b) => {
                let bits = if *op == BinOp::And { Op::And } else { Op::Or };
                let (a, b) = (self.eval(a, Some(BOOL), None)?, self.eval(b, Some(BOOL), None)?);
                let (Val::S(a), Val::S(b)) = (a.v, b.v) else { return err(e.pos, "expected true or false") };
                Ok(Ex { ty: BOOL, v: Val::S(self.bin(bits, T::I8, a, b)) })
            }
            ExprK::Bin(BinOp::And | BinOp::Or, ..) | ExprK::Is(..) => {
                let d = self.v(T::I8);
                let (t, f, end) = (self.block(), self.block(), self.block());
                self.cond(e, t, f)?;
                for (b, c) in [(t, 1), (f, 0)] {
                    self.switch(b);
                    self.ins(I::Mov(d, O::C(c)));
                    self.term(Term::Jmp(end));
                }
                self.switch(end);
                s(BOOL, O::V(d))
            }
            ExprK::Bin(op, a, b) => self.binary(*op, a, b, want, pos),
            ExprK::Cast(x, te) => {
                let to = self.ty(te)?;
                if let Tk::Lanes(..) = self.t.k(to) {
                    return self.lanes_cast(x, to, pos);
                }
                let lit = match (&x.k, self.t.k(to)) {
                    (ExprK::Int(v), Tk::Int(b, sg)) => *b == 64 || *v < 1u64 << (*b - *sg as u8),
                    (ExprK::Int(_) | ExprK::Float(_), Tk::Float(_)) => true,
                    _ => false,
                };
                let (from, o) = self.scalar(x, if lit { Some(to) } else { None })?;
                let o = self.cast(from, to, o, pos)?;
                s(to, o)
            }
            ExprK::List(items) => self.list_lit(items, want, dst, pos),
            ExprK::Repeat(x, n) => {
                let env = self.env();
                let n = self.t.const_int(n, &env)?;
                let et = match want.map(|w| self.t.k(w)) {
                    Some(Tk::Array(e, _)) => Some(*e),
                    _ => None,
                };
                let ex = self.value(x, et)?;
                self.t.value_ty(ex.ty, x.pos)?;
                let l = self.t.layout(ex.ty);
                if !l.copy {
                    return err_help(
                        pos,
                        format!("`[value; n]` needs a plain value, and {} owns memory", self.t.name(ex.ty)),
                        "use a list and push each item",
                    );
                }
                if n < 0 || (n as u64).saturating_mul(l.size as u64) > 1 << 20 {
                    return err_help(pos, "this array does not fit on the stack (limit 1 MB)", "use a list: `list(n, value)`");
                }
                let ty = self.t.id(Tk::Array(ex.ty, n as u64));
                let a = dst.unwrap_or_else(|| self.slot(ty));
                if ex.v == Val::S(O::C(0)) {
                    self.ins(I::Zero(a, n as u32 * l.size));
                } else {
                    self.counted(O::C(n), |s, i| {
                        let at = s.offset(a, O::V(i), l.size);
                        s.put(at, ex.ty, ex.v);
                        Ok(())
                    })?;
                }
                Ok(Ex { ty, v: Val::M(a, true) })
            }
            ExprK::Struct(n, targs, vals) => self.struct_lit(*n, targs, vals, want, dst, pos),
            ExprK::Call(c, args) => self.call(c, args, want, dst, pos),
            ExprK::If(c, t, f) => self.if_ex(c, t, f.as_deref(), want, dst, false),
            ExprK::Match(x, m, arms) => self.match_ex(x, *m, arms, want, dst, false, pos),
            ExprK::Dot(..) => err(pos, "expected a call here"),
            ExprK::Block(b) => self.block_ex(b, want, dst, false),
            ExprK::Try(x) => self.try_ex(x, pos),
            ExprK::Closure(c) => {
                let hint = self.hint(want);
                self.closure_value(c, &hint, dst, pos)
            }
            ExprK::Tuple(items) => self.tuple(items, want, dst),
            ExprK::Asm(a) => self.asm(a, pos),
            ExprK::Boxed(x) => {
                let ex = self.value(x, want)?;
                self.t.value_ty(ex.ty, x.pos)?;
                Ok(self.boxed(ex, None))
            }
        }
    }
    /// The operand, and what the operator gives if the program declares it.
    fn own_unary(&mut self, op: &str, x: &Expr, want: Option<Ty>, pos: Pos) -> Res<(Ex, Option<Ex>)> {
        let ex = self.eval(x, want, None)?;
        self.guard_val(ex);
        let ex = self.open(Ex { ty: ex.ty, v: if let Val::M(a, _) = ex.v { Val::M(a, false) } else { ex.v } });
        let r = self.own_op(op, &[ex], pos)?;
        Ok((ex, r))
    }

    fn env(&self) -> Env {
        Env { file: self.fb.file, gen: self.fb.gen.clone() }
    }
    fn ty(&mut self, t: &TyE) -> Res<Ty> {
        let env = self.env();
        self.t.resolve(t, &env)
    }
    fn int_lit(&mut self, v: u64, neg: bool, want: Option<Ty>, pos: Pos) -> Res<Ex> {
        let ty = match want.map(|w| (w, self.t.k(w))) {
            Some((w, Tk::Int(..))) => w,
            Some((_, Tk::Float(_))) => return self.float_lit(if neg { -(v as f64) } else { v as f64 }, want),
            _ => I64,
        };
        let Tk::Int(bits, signed) = *self.t.k(ty) else { unreachable!() };
        let max = match (signed, neg) {
            (true, _) => (1u64 << (bits - 1)) - 1 + neg as u64,
            (false, true) => 0,
            (false, false) => u64::MAX >> (64 - bits),
        };
        if v > max {
            return err(pos, format!("{}{v} does not fit in {}", if neg { "-" } else { "" }, self.t.name(ty)));
        }
        let c = if neg { (v as i64).wrapping_neg() } else { v as i64 };
        Ok(Ex { ty, v: Val::S(O::C(narrow(c, self.t.scalar(ty).unwrap()))) })
    }
    fn float_lit(&mut self, f: f64, want: Option<Ty>) -> Res<Ex> {
        let (ty, t, bits) = if want == Some(F32) { (F32, T::F32, (f as f32).to_bits() as u64) } else { (F64, T::F64, f.to_bits()) };
        let d = self.v(t);
        self.ins(I::FConst(d, bits));
        Ok(Ex { ty, v: Val::S(O::V(d)) })
    }
    fn name(&mut self, n: Sym, targs: &[TyE], want: Option<Ty>, dst: Option<Addr>, pos: Pos) -> Res<Ex> {
        if let Some(v) = self.find(n) {
            if let Tk::Fn(..) = self.t.k(self.fb.vars[v].ty) {
                return Ok(Ex { ty: self.fb.vars[v].ty, v: Val::None });
            }
            let p = self.place(&Expr::new(pos, ExprK::Name(n, vec![])), false)?;
            return Ok(self.read(&p));
        }
        match self.t.lookup(self.fb.file, n, pos)? {
            Some(Def::Const(c)) => self.constant(c, dst),
            Some(Def::Variant(en, i)) => self.variant(en, i, targs, &[], want, dst, pos),
            Some(Def::Fn(d)) => Ok(Ex { ty: self.t.id(Tk::Fn(d, vec![])), v: Val::None }),
            None if n.str() == "null" => Ok(Ex { ty: PTR, v: Val::S(O::C(0)) }),
            _ => {
                let near: Vec<Sym> = self.fb.names.iter().map(|x| x.0).collect();
                Err(self.t.unknown("name", n, self.fb.file, pos, &near))
            }
        }
    }
    fn slice(&mut self, b: &Expr, from: Option<&Expr>, to: Option<&Expr>, pos: Pos) -> Res<Ex> {
        let from = match from {
            Some(f) => self.position(f)?,
            None => O::C(0),
        };
        let to = match to {
            Some(t) => Some(self.position(t)?),
            None => None,
        };
        let p = self.place(b, false)?;
        let p = self.open_place(p);
        let (ty, ptr, len) = match (self.t.k(p.ty).clone(), p.loc) {
            (Tk::Str | Tk::List(_), Loc::M(a)) => (p.ty, self.load(T::I64, a), self.load(T::I64, a.plus(8))),
            (Tk::Array(e, n) | Tk::Lanes(e, n), Loc::M(a)) => (self.t.id(Tk::List(e)), self.lea(a), O::C(n as i64)),
            _ => return err(pos, format!("{} cannot be sliced", self.t.name(p.ty))),
        };
        let to = to.unwrap_or(len);
        let too_far = self.cmp(Cc::Ugt, T::I64, to, len);
        let crossed = self.cmp(Cc::Ugt, T::I64, from, to);
        let bad = self.bin(Op::Or, T::I8, O::V(too_far), O::V(crossed));
        let bad = self.reg(T::I8, bad);
        self.cold_if(bad, |s| {
            let [x, y] = s.loc_args(pos);
            s.std_call("__panic_slice", &[x, y, from, to, len, O::C(0)]);
            Ok(())
        })?;
        let size = self.item_size(ty);
        let skip = self.bin(Op::Mul, T::I64, from, O::C(size as i64));
        let ptr = self.bin(Op::Add, T::I64, ptr, skip);
        let n = self.bin(Op::Sub, T::I64, to, from);
        let out = self.slot(ty);
        self.ins(I::Store(T::I64, out, ptr));
        self.ins(I::Store(T::I64, out.plus(8), n));
        // Capacity 0: storage that belongs to someone else.
        self.ins(I::Store(T::I64, out.plus(16), O::C(0)));
        Ok(Ex { ty, v: Val::M(out, false) })
    }

    fn binary(&mut self, op: BinOp, a: &Expr, b: &Expr, want: Option<Ty>, pos: Pos) -> Res<Ex> {
        let shift = matches!(op, BinOp::Shl | BinOp::Shr);
        let hint = if op.is_cmp() { None } else { want.map(|w| self.unboxed(w)).filter(|w| !matches!(self.t.k(*w), Tk::Any(_))) };
        if a.untyped && !b.untyped && !shift {
            let r = self.eval(b, hint, None)?;
            let r = self.open(r);
            let r = Ex { ty: r.ty, v: if let Val::S(o) = r.v { Val::S(self.snap(o)) } else { r.v } };
            self.guard_val(r);
            let want = self.op_hint(op, 1, r.ty, true).unwrap_or(r.ty);
            let l = self.eval(a, Some(want), None)?;
            return self.binop(op, l, r, pos, b.pos);
        }
        let l = self.eval(a, hint, None)?;
        let l = self.open(l);
        // Later parts of the expression must not change what was read.
        let locks = self.fb.locks.len();
        let v = match l.v {
            Val::S(o) => Val::S(self.snap(o)),
            Val::M(..) => {
                let root = self.root(a);
                self.lock(root, false);
                Val::M(self.hold(l), false)
            }
            v => v,
        };
        let l = Ex { ty: l.ty, v };
        let other = self.op_hint(op, 0, l.ty, b.untyped);
        let r = self.eval(b, if shift { other } else { other.or(Some(l.ty)) }, None)?;
        self.fb.locks.truncate(locks);
        self.guard_val(r);
        let r = self.open(r);
        self.binop(op, l, r, pos, b.pos)
    }
    fn binop(&mut self, op: BinOp, l: Ex, r: Ex, pos: Pos, rpos: Pos) -> Res<Ex> {
        if l.ty == NEVER || r.ty == NEVER {
            return Ok(Ex { ty: NEVER, v: Val::None });
        }
        if !self.t.ops.is_empty() {
            // `!=`, `>`, `<=` and `>=` follow from `==` and `<`.
            let (name, a, b, not) = match op {
                BinOp::Ne => ("==", l, r, true),
                BinOp::Gt => ("<", r, l, false),
                BinOp::Le => ("<", r, l, true),
                BinOp::Ge => ("<", l, r, true),
                _ => (crate::parse::op_str(op), l, r, false),
            };
            if let Some(x) = self.own_op(name, &[a, b], pos)? {
                let v = match x.v {
                    Val::S(o) if not => Val::S(self.bin(Op::Xor, T::I8, o, O::C(1))),
                    v => v,
                };
                return Ok(Ex { ty: x.ty, v });
            }
        }
        if [l.ty, r.ty].iter().any(|t| matches!(self.t.k(*t), Tk::Lanes(..))) {
            return self.lanes_op(op, l, r, pos);
        }
        if l.ty == PTR && matches!(op, BinOp::Add | BinOp::Sub) {
            return self.ptr_op(op, l, r, rpos);
        }
        if matches!(op, BinOp::Shl | BinOp::Shr) {
            let (Val::S(x), Val::S(y), &Tk::Int(bits, signed), Tk::Int(..)) = (l.v, r.v, self.t.k(l.ty), self.t.k(r.ty)) else {
                return err(pos, format!("cannot shift {} by {}", self.t.name(l.ty), self.t.name(r.ty)));
            };
            let t = self.t.scalar(l.ty).unwrap();
            let y = self.cast(r.ty, l.ty, y, pos)?;
            // Only the low bits of the distance count, so nothing is undefined.
            let y = match y {
                O::C(c) => O::C(c & (bits as i64 - 1)),
                y => self.bin(Op::And, t, y, O::C(bits as i64 - 1)),
            };
            let o = match (op, signed) {
                (BinOp::Shl, _) => Op::Shl,
                (_, true) => Op::AShr,
                _ => Op::LShr,
            };
            let r = self.bin(o, t, x, y);
            return Ok(Ex { ty: l.ty, v: Val::S(r) });
        }
        if l.ty != r.ty && [l.ty, r.ty].iter().any(|t| matches!(self.t.k(*t), Tk::Struct(..) | Tk::Enum(..))) {
            let (n, a, b) = (crate::parse::op_str(op), self.t.name(l.ty), self.t.name(r.ty));
            return err_help(pos, format!("there is no `{n}` between {a} and {b}"), format!("declare one: `fn {n}(a: {a}, b: {b}) -> ... {{ ... }}`"));
        }
        self.same(l.ty, r.ty, rpos)?;
        if op.is_cmp() {
            let o = self.compare(op, l, r, pos)?;
            return Ok(Ex { ty: BOOL, v: Val::S(o) });
        }
        if let (STR, BinOp::Add, Val::M(x, _), Val::M(y, _)) = (l.ty, op, l.v, r.v) {
            let out = self.slot(STR);
            let f = self.std_fn("__concat");
            let args = vec![self.lea(out), self.lea(x), self.lea(y)];
            self.ins(I::Call(None, f, args));
            return Ok(Ex { ty: STR, v: Val::M(out, true) });
        }
        let (Val::S(x), Val::S(y)) = (l.v, r.v) else {
            let (n, a) = (crate::parse::op_str(op), self.t.name(l.ty));
            let m = format!("`{n}` does not work on {a}");
            return match self.t.k(l.ty) {
                Tk::Struct(..) | Tk::Enum(..) => err_help(pos, m, format!("declare it: `fn {n}(a: {a}, b: {a}) -> {a} {{ ... }}`")),
                _ => err(pos, m),
            };
        };
        let o = self.arith(op, l.ty, x, y, pos)?;
        Ok(Ex { ty: l.ty, v: Val::S(o) })
    }
    fn arith(&mut self, op: BinOp, ty: Ty, a: O, b: O, pos: Pos) -> Res<O> {
        let t = self.t.scalar(ty).unwrap();
        let bad = err(pos, format!("`{}` does not work on {}", crate::parse::op_str(op), self.t.name(ty)));
        let signed = match *self.t.k(ty) {
            Tk::Float(_) => {
                let f = match op {
                    BinOp::Add => FOp::Add,
                    BinOp::Sub => FOp::Sub,
                    BinOp::Mul => FOp::Mul,
                    BinOp::Div => FOp::Div,
                    _ => return bad,
                };
                let (a, b, d) = (self.reg(t, a), self.reg(t, b), self.v(t));
                self.ins(I::FBin(f, d, a, b));
                return Ok(O::V(d));
            }
            Tk::Bool if matches!(op, BinOp::BitAnd | BinOp::BitOr | BinOp::BitXor) => false,
            Tk::Int(_, s) => s,
            _ => return bad,
        };
        let o = match op {
            BinOp::Add => Op::Add,
            BinOp::Sub => Op::Sub,
            BinOp::Mul => Op::Mul,
            BinOp::BitAnd => Op::And,
            BinOp::BitOr => Op::Or,
            BinOp::BitXor => Op::Xor,
            BinOp::Div if signed => Op::SDiv,
            BinOp::Div => Op::UDiv,
            BinOp::Rem if signed => Op::SRem,
            BinOp::Rem => Op::URem,
            _ => return bad,
        };
        if !matches!(op, BinOp::Div | BinOp::Rem) {
            return Ok(self.bin(o, t, a, b));
        }
        let word = if op == BinOp::Div { "division" } else { "remainder" };
        // The smallest number divided by -1 wraps, like all arithmetic.
        match b {
            O::C(0) => return err(pos, format!("{word} by zero")),
            O::C(-1) if signed => return Ok(if op == BinOp::Div { self.bin(Op::Sub, t, O::C(0), a) } else { O::C(0) }),
            O::C(_) => return Ok(self.bin(o, t, a, b)),
            _ => {}
        }
        let z = self.cmp(Cc::Eq, t, b, O::C(0));
        self.cold_if(z, |s| {
            s.panic(pos, &format!("{word} by zero"));
            Ok(())
        })?;
        if !signed {
            return Ok(self.bin(o, t, a, b));
        }
        let d = self.v(t);
        let m = self.cmp(Cc::Eq, t, b, O::C(-1));
        let (neg, div, end) = (self.block(), self.block(), self.block());
        self.term(Term::Br(m, neg, div));
        self.switch(div);
        self.ins(I::Bin(o, d, a, b));
        self.term(Term::Jmp(end));
        self.switch(neg);
        self.fb.f.blocks[neg as usize].cold = true;
        self.ins(if op == BinOp::Div { I::Bin(Op::Sub, d, O::C(0), a) } else { I::Mov(d, O::C(0)) });
        self.term(Term::Jmp(end));
        self.switch(end);
        Ok(O::V(d))
    }
    fn compare(&mut self, op: BinOp, l: Ex, r: Ex, pos: Pos) -> Res<O> {
        let eq = matches!(op, BinOp::Eq | BinOp::Ne);
        let cc = |signed: bool| match (op, signed) {
            (BinOp::Eq, _) => Cc::Eq,
            (BinOp::Ne, _) => Cc::Ne,
            (BinOp::Lt, true) => Cc::Slt,
            (BinOp::Le, true) => Cc::Sle,
            (BinOp::Gt, true) => Cc::Sgt,
            (BinOp::Ge, true) => Cc::Sge,
            (BinOp::Lt, _) => Cc::Ult,
            (BinOp::Le, _) => Cc::Ule,
            (BinOp::Gt, _) => Cc::Ugt,
            _ => Cc::Uge,
        };
        match (l.v, r.v) {
            (Val::S(a), Val::S(b)) => {
                let t = self.t.scalar(l.ty).unwrap();
                let signed = match self.t.k(l.ty) {
                    Tk::Int(_, s) => *s,
                    Tk::Float(_) => true,
                    _ if eq => false,
                    _ => return err(pos, format!("{} values have no order", self.t.name(l.ty))),
                };
                if t.float() {
                    let (a, b, d) = (self.reg(t, a), self.reg(t, b), self.v(T::I8));
                    self.ins(I::FCmp(cc(true), d, a, b));
                    return Ok(O::V(d));
                }
                Ok(O::V(self.cmp(cc(signed), t, a, b)))
            }
            (Val::M(a, _), Val::M(b, _)) if eq => {
                let o = self.equal(l.ty, a, b);
                Ok(if op == BinOp::Ne { self.bin(Op::Xor, T::I8, o, O::C(1)) } else { o })
            }
            (Val::M(a, _), Val::M(b, _)) if l.ty == STR => {
                let (a, b) = (self.lea(a), self.lea(b));
                let o = self.std_call("__order", &[a, b]);
                Ok(O::V(self.cmp(cc(true), T::I64, o, O::C(0))))
            }
            _ => {
                let name = self.t.name(l.ty);
                err_help(pos, format!("{name} values have no order"), format!("compare one of its fields, or declare `fn <(a: {name}, b: {name}) -> bool {{ ... }}`"))
            }
        }
    }
    fn cast(&mut self, from: Ty, to: Ty, o: O, pos: Pos) -> Res<O> {
        if from == to {
            return Ok(o);
        }
        let signed = match (self.t.k(from), self.t.k(to)) {
            (Tk::Float(_), Tk::Int(_, s)) => *s,
            (Tk::Int(_, s), Tk::Int(..) | Tk::Float(_)) => *s,
            (Tk::Float(_), Tk::Float(_)) => true,
            (Tk::Bool, Tk::Int(..)) => false,
            (Tk::Enum(..), Tk::Int(..)) if self.t.scalar(from).is_some() => false,
            (Tk::Ptr, Tk::Int(64, _)) | (Tk::Int(64, _), Tk::Ptr) => false,
            _ => return err(pos, format!("cannot convert {} to {}", self.t.name(from), self.t.name(to))),
        };
        let (ft, tt) = (self.t.scalar(from).unwrap(), self.t.scalar(to).unwrap());
        if ft == tt {
            return Ok(o);
        }
        if let (O::C(c), false) = (o, tt.float()) {
            return Ok(O::C(narrow(widen(c, ft, signed), tt)));
        }
        let (r, d) = (self.reg(ft, o), self.v(tt));
        self.ins(I::Cast(d, r, signed));
        Ok(O::V(d))
    }

    // ---- control flow ----

    /// Branches to `t` or `f`. Values made while testing are freed first.
    fn cond(&mut self, e: &Expr, t: B, f: B) -> Res<()> {
        if self.cond_is(e, t, f)? {
            return Ok(());
        }
        match &e.k {
            ExprK::Bin(op @ (BinOp::And | BinOp::Or), a, b) => {
                let m = self.block();
                if *op == BinOp::And {
                    self.cond(a, m, f)?;
                } else {
                    self.cond(a, t, m)?;
                }
                self.switch(m);
                self.cond(b, t, f)?;
            }
            ExprK::Un(UnOp::Not, x) => self.cond(x, f, t)?,
            ExprK::Bool(b) => self.term(Term::Jmp(if *b { t } else { f })),
            _ => {
                self.push_scope();
                let ex = self.eval(e, Some(BOOL), None)?;
                let ex = self.open(ex);
                self.same(BOOL, ex.ty, e.pos)?;
                if let (Val::S(O::C(c)), true) = (ex.v, self.is_std[self.fb.file as usize]) {
                    // Settled while compiling, such as `__threads()`.
                    self.pop_scope();
                    self.term(Term::Jmp(if c != 0 { t } else { f }));
                    return Ok(());
                }
                let v = if let Val::S(o) = ex.v { self.reg(T::I8, o) } else { self.reg(T::I8, O::C(0)) };
                self.pop_scope();
                self.term(Term::Br(v, t, f));
            }
        }
        Ok(())
    }
    fn join(&mut self, want: Option<Ty>, dst: Option<Addr>, discard: bool) -> Join {
        let end = self.block();
        Join { want, dst, discard, ty: None, out: Val::None, end, moved: Moved::new() }
    }
    /// One branch of an `if` or `match`: its value goes to the shared result.
    fn branch(&mut self, j: &mut Join, pos: Pos, body: impl FnOnce(&mut Self, Option<Ty>, Option<Addr>) -> Res<Ex>) -> Res<()> {
        let dst = if let Val::M(a, _) = j.out { Some(a) } else { j.dst };
        let ex = body(self, j.ty.or(j.want), dst)?;
        // A branch that leaves has no value. One that cannot run still has a type.
        if ex.ty == NEVER || (j.discard && !self.fb.reach) {
            return Ok(());
        }
        if !j.discard {
            match j.ty {
                Some(t) => self.same(t, ex.ty, pos)?,
                None => {
                    j.ty = Some(ex.ty);
                    j.out = match ex.v {
                        Val::S(_) => Val::S(O::V(self.v(self.t.scalar(ex.ty).unwrap()))),
                        v => v,
                    };
                }
            }
            match (j.out, ex.v) {
                (Val::S(O::V(d)), Val::S(o)) => self.ins(I::Mov(d, o)),
                (Val::M(a, _), v) => self.put(a, ex.ty, v),
                _ => {}
            }
        }
        if self.fb.reach {
            j.moved.extend(self.fb.moved.clone());
        }
        self.term(Term::Jmp(j.end));
        Ok(())
    }
    fn joined(&mut self, j: Join) -> Ex {
        self.switch(j.end);
        self.fb.moved = j.moved;
        match j.ty {
            None if !self.fb.reach => Ex { ty: NEVER, v: Val::None },
            t => Ex { ty: t.unwrap_or(UNIT), v: j.out },
        }
    }
    fn if_ex(&mut self, c: &Expr, t: &crate::ast::Block, f: Option<&Expr>, want: Option<Ty>, dst: Option<Addr>, discard: bool) -> Res<Ex> {
        let discard = discard || f.is_none();
        let fb = self.block();
        self.push_scope();
        let locks = self.fb.locks.len();
        self.holds(c, fb, self.fb.scopes.len() - 1)?;
        let mut j = self.join(want, dst, discard);
        let before = self.fb.moved.clone();
        // Library code asks about types and the kind of build. What the answer rules out
        // is not even looked at, which would take time and bring in more functions.
        let skip = discard && self.is_std[self.fb.file as usize];
        self.branch(&mut j, t.tail.as_ref().map_or(t.end, |t| t.pos), |s, w, d| {
            let r = if skip && !s.fb.reach { NOTHING } else { s.block_ex(t, w, d, discard)? };
            s.fb.locks.truncate(locks);
            s.pop_scope();
            Ok(r)
        })?;
        self.switch(fb);
        self.fb.moved = before;
        match f {
            Some(_) if skip && !self.fb.reach => {}
            Some(f) => self.branch(&mut j, f.pos, |s, w, d| s.tail_ex(f, w, d, discard))?,
            None => self.branch(&mut j, c.pos, |_, _, _| Ok(NOTHING))?,
        }
        Ok(self.joined(j))
    }
    /// The last expression of a block or branch.
    fn tail_ex(&mut self, e: &Expr, want: Option<Ty>, dst: Option<Addr>, discard: bool) -> Res<Ex> {
        if discard {
            self.discard(e)?;
            return Ok(NOTHING);
        }
        if let ExprK::Block(b) = &e.k {
            return self.block_ex(b, want, dst, false);
        }
        self.push_scope();
        let r = self.own(e, want, dst)?;
        self.pop_scope();
        Ok(r)
    }
    fn discard(&mut self, e: &Expr) -> Res<()> {
        if let ExprK::If(c, t, None) = &e.k {
            if let Some((pos, to, new)) = self.store_anyway(c, t) {
                self.push_scope();
                self.assign(None, &to, &new, pos)?;
                self.pop_scope();
                return Ok(());
            }
        }
        match &e.k {
            ExprK::If(c, t, f) => self.if_ex(c, t, f.as_deref(), None, None, true)?,
            ExprK::Match(x, m, arms) => self.match_ex(x, *m, arms, None, None, true, e.pos)?,
            ExprK::Block(b) => self.block_ex(b, None, None, true)?,
            _ => {
                self.push_scope();
                let ex = self.eval(e, None, None)?;
                self.guard_val(ex);
                self.pop_scope();
                ex
            }
        };
        Ok(())
    }
    fn block_ex(&mut self, b: &crate::ast::Block, want: Option<Ty>, dst: Option<Addr>, discard: bool) -> Res<Ex> {
        self.push_scope();
        let outside = self.fb.raw;
        self.fb.raw |= b.raw;
        for s in &b.stmts {
            self.stmt(s)?;
        }
        let ex = match &b.tail {
            Some(t) => self.tail_ex(t, want, dst, discard)?,
            None if self.fb.reach => NOTHING,
            None => Ex { ty: NEVER, v: Val::None },
        };
        self.fb.raw = outside;
        self.pop_scope();
        Ok(ex)
    }

    /// "Option" or "Result" when the type is one of those two library enums.
    fn outcome(&self, ty: Ty) -> &'static str {
        match self.t.k(ty) {
            Tk::Enum(d, _) if self.t.enums[*d as usize].1 == 0 => self.t.enums[*d as usize].0.name.str(),
            _ => "",
        }
    }
    fn payload(&mut self, ty: Ty, a: Addr) -> Ex {
        let (ty, o) = self.t.variants(ty).list[0].1[0];
        let v = match self.load_ty(ty, a.plus(o)) {
            Val::M(a, _) => Val::M(a, true),
            v => v,
        };
        Ex { ty, v }
    }
    fn try_ex(&mut self, x: &Expr, pos: Pos) -> Res<Ex> {
        let ex = self.value(x, None)?;
        let ex = self.unbox(ex, None);
        let kind = self.outcome(ex.ty);
        let (Val::M(a, _), "Option" | "Result") = (ex.v, kind) else {
            return err(pos, format!("`?` needs an Option or a Result, found {}", self.t.name(ex.ty)));
        };
        self.no_probe(pos)?;
        let ret = self.fb.ret;
        let vars = self.t.variants(ex.ty);
        let fail = vars.list[1].1.first().copied();
        if self.outcome(ret) != kind || self.t.variants(ret).list[1].1.first().map(|p| p.0) != fail.map(|p| p.0) {
            let need = match fail {
                Some((t, _)) => format!("Result<..., {}>", self.t.name(t)),
                None => "Option<...>".into(),
            };
            return err_help(
                pos,
                format!("`?` returns early, so this function would have to return {need}, not {}", self.t.name(ret)),
                "handle the value with `match`, `unwrap` or `unwrap_or`",
            );
        }
        let tag = self.load(T::I32, a);
        let bad = self.cmp(Cc::Ne, T::I32, tag, O::C(0));
        let (b, ok) = (self.block(), self.block());
        self.term(Term::Br(bad, b, ok));
        self.switch(b);
        // Free first: a half-built result may already sit in the return slot.
        self.leave(0);
        let out = self.fb.sret.unwrap();
        self.ins(I::Store(T::I32, out, O::C(1)));
        if let Some((t, o)) = fail {
            let v = self.load_ty(t, a.plus(o));
            let to = self.t.variants(ret).list[1].1[0].1;
            self.put(out.plus(to), t, v);
        }
        self.term(Term::Ret(None));
        self.switch(ok);
        Ok(self.payload(ex.ty, a))
    }

    /// Leaving early needs to know what the function returns.
    fn no_probe(&self, pos: Pos) -> Res<()> {
        if self.fb.probe {
            return err_help(pos, "cannot tell what this function returns", "write it: `fn(...) -> i64 { ... }`");
        }
        Ok(())
    }

    // ---- statements ----

    /// A variable from outside a loop may not still be empty when it repeats.
    fn no_loop_moves(&self, before: &Moved, vars: usize) -> Res<()> {
        match self.fb.moved.iter().find(|(v, _)| v.0 < vars && !before.contains_key(v)) {
            Some((v, p)) if self.fb.reach => err_help(
                *p,
                format!("`{}` is moved in a loop, so it would be empty the second time", self.fb.vars[v.0].name),
                "use `copy(...)`, or assign it a new value before the loop repeats",
            ),
            _ => Ok(()),
        }
    }
    fn looped(&mut self, label: Option<Sym>, brk: B, cont: B, body: impl FnOnce(&mut Self) -> Res<()>) -> Res<()> {
        let (vars, scopes, before) = (self.fb.vars.len(), self.fb.scopes.len(), self.fb.moved.clone());
        self.fb.loops.push(Loop { label, brk, cont, scopes, vars, before: before.clone(), moved_out: Moved::new() });
        body(self)?;
        self.no_loop_moves(&before, vars)?;
        self.term(Term::Jmp(cont));
        let l = self.fb.loops.pop().unwrap();
        self.fb.moved = before;
        self.fb.moved.extend(l.moved_out);
        Ok(())
    }
    fn stmt(&mut self, s: &Stmt) -> Res<()> {
        let old = self.place_at(s.pos);
        let r = self.stmt_in(s);
        self.fb.pos = old;
        r
    }
    fn stmt_in(&mut self, s: &Stmt) -> Res<()> {
        let pos = s.pos;
        match &s.k {
            StmtK::Expr(e) => self.discard(e)?,
            StmtK::Let { name, ty, init, mutable } => {
                self.push_scope();
                let want = match ty {
                    Some(t) => {
                        let ty = self.ty(t)?;
                        self.t.value_ty(ty, t.pos)?;
                        Some(ty)
                    }
                    None => None,
                };
                let ex = self.value(init, want)?;
                let ty = want.unwrap_or(ex.ty);
                self.pop_scope();
                if ty == NEVER {
                    return Ok(());
                }
                if ty == UNIT && self.is_std[self.fb.file as usize] {
                    // Lets library code keep whatever a function gives.
                    self.declare(*name, ty, Loc::None, false, false);
                    return Ok(());
                }
                self.t.value_ty(ty, init.pos)?;
                let loc = match (ex.v, self.t.scalar(ty)) {
                    (Val::S(O::V(v)), _) if !*mutable => Loc::V(v),
                    (v, Some(t)) => {
                        let d = self.v(t);
                        if let Val::S(o) = v {
                            self.ins(I::Mov(d, o));
                        }
                        if *mutable {
                            self.fb.changing.insert(d);
                        }
                        Loc::V(d)
                    }
                    (Val::M(a, _), _) => {
                        self.guard(a, ty);
                        Loc::M(a)
                    }
                    _ => Loc::M(self.slot(ty)),
                };
                self.declare(*name, ty, loc, *mutable, true);
            }
            StmtK::LetPat { pat, init, mutable, other } => self.let_pat(pat, init, *mutable, other.as_ref())?,
            StmtK::Label(n, inner) => {
                if self.fb.loops.iter().any(|l| l.label == Some(*n)) {
                    return err(pos, format!("a loop around this one is already called `{n}`"));
                }
                self.fb.label = Some(*n);
                self.stmt(inner)?;
            }
            StmtK::Assign(op, lhs, rhs) => {
                self.push_scope();
                self.assign(*op, lhs, rhs, pos)?;
                self.pop_scope();
            }
            StmtK::While(c, body) => {
                let label = self.fb.label.take();
                let (test, end) = (self.block(), self.block());
                self.term(Term::Jmp(test));
                self.fb.depth += 1;
                self.switch(test);
                self.looped(label, end, test, |s| {
                    s.push_scope();
                    let (locks, vars) = (s.fb.locks.len(), s.fb.vars.len());
                    s.holds(c, end, s.fb.scopes.len() - 1)?;
                    s.no_loop_moves(&l_before(s, s.fb.loops.len() - 1), vars)?;
                    s.block_ex(body, None, None, true)?;
                    s.fb.locks.truncate(locks);
                    s.pop_scope();
                    Ok(())
                })?;
                self.fb.depth -= 1;
                self.switch(end);
            }
            StmtK::ForRange { var, from, to, incl, by, body } => {
                let label = self.fb.label.take();
                self.push_scope();
                let (a, b);
                if from.untyped && !to.untyped {
                    b = self.value(to, None)?;
                    a = self.value(from, Some(b.ty))?;
                } else {
                    a = self.value(from, None)?;
                    b = self.value(to, Some(a.ty))?;
                }
                let (&Tk::Int(_, signed), Val::S(x), Val::S(n)) = (self.t.k(a.ty), a.v, b.v) else {
                    return err(from.pos, format!("a range needs integers, found {}", self.t.name(a.ty)));
                };
                let t = self.t.scalar(a.ty).unwrap();
                let i = self.v(t);
                self.ins(I::Mov(i, x));
                let less = match (by, incl, signed) {
                    (Some((true, _)), true, true) => Cc::Sge,
                    (Some((true, _)), true, false) => Cc::Uge,
                    (Some((true, _)), false, true) => Cc::Sgt,
                    (Some((true, _)), false, false) => Cc::Ugt,
                    (_, true, true) => Cc::Sle,
                    (_, true, false) => Cc::Ule,
                    (_, false, true) => Cc::Slt,
                    _ => Cc::Ult,
                };
                let step = match by {
                    Some((down, e)) => Some((self.step(e, a.ty)?, *down, *incl)),
                    None if *incl => Some((O::C(1), false, true)),
                    None => None,
                };
                self.count_loop(label, i, t, n, less, step, |s| {
                    s.push_scope();
                    s.declare(*var, a.ty, Loc::V(i), false, true);
                    s.block_ex(body, None, None, true)?;
                    s.pop_scope();
                    Ok(())
                })?;
                self.pop_scope();
            }
            StmtK::ForIn { idx, var, mutable, list, body } => {
                let label = self.fb.label.take();
                if let (false, Some(steps)) = (*mutable, self.steps(list, body)) {
                    return self.over_steps(label, *idx, *var, steps, body);
                }
                self.push_scope();
                let locks = self.fb.locks.len();
                let p = if let ExprK::Slice(b, ..) = &list.k {
                    if *mutable {
                        return err_help(list.pos, "a slice cannot be changed", "loop over positions with `for i in a..b`");
                    }
                    let ex = self.eval(list, None, None)?;
                    Place { ty: ex.ty, loc: Loc::M(self.hold(ex)), root: self.root(b) }
                } else {
                    self.fb.one_item = matches!(list.k, ExprK::Field(..));
                    let p = self.place(list, *mutable)?;
                    self.open_place(p)
                };
                self.lock(p.root, *mutable);
                let (Some(et), Loc::M(a)) = (self.elem(p.ty), p.loc) else {
                    return err_help(
                        list.pos,
                        format!("cannot loop over {}", self.t.name(p.ty)),
                        "loop over a list, an array, a string, or a range like `0..n`",
                    );
                };
                let soa = matches!(self.t.k(p.ty), Tk::Soa(_));
                let (data, n) = match *self.t.k(p.ty) {
                    Tk::Array(_, n) | Tk::Lanes(_, n) => (self.lea(a), O::C(n as i64)),
                    _ => (self.load(T::I64, a), self.load(T::I64, a.plus(8))),
                };
                let cap = if soa { self.load(T::I64, a.plus(16)) } else { O::C(0) };
                let data = self.reg(T::I64, data);
                let i = self.v(T::I64);
                self.ins(I::Mov(i, O::C(0)));
                self.count_loop(label, i, T::I64, n, Cc::Slt, None, |s| {
                    s.push_scope();
                    if let Some(x) = idx {
                        s.declare(*x, I64, Loc::V(i), false, true);
                    }
                    let loc = if soa {
                        Loc::Soa(data, s.reg(T::I64, cap), O::V(i))
                    } else {
                        let size = s.t.layout(et).size;
                        let at = s.offset(Addr::v(data), O::V(i), size);
                        match s.t.scalar(et) {
                            Some(t) if !*mutable => {
                                let o = s.load(t, at);
                                Loc::V(s.reg(t, o))
                            }
                            _ => Loc::M(at),
                        }
                    };
                    s.declare(*var, et, loc, *mutable, false);
                    s.block_ex(body, None, None, true)?;
                    s.pop_scope();
                    Ok(())
                })?;
                self.fb.locks.truncate(locks);
                self.pop_scope();
            }
            StmtK::Return(e) => {
                self.no_probe(pos)?;
                let ret = self.fb.ret;
                match e {
                    None if ret == UNIT => {
                        self.leave(0);
                        self.term(Term::Ret(None));
                    }
                    None => return err(pos, format!("this function must return {}", self.t.name(ret))),
                    Some(e) if ret == UNIT || ret == NEVER => return err(e.pos, "this function returns nothing"),
                    Some(e) => {
                        self.push_scope();
                        // Returning from inside a half-built result: that slot is busy.
                        let sret = self.fb.sret;
                        let busy = sret.is_some_and(|s| self.fb.scopes.iter().any(|x| x.drops.iter().any(|d| d.1.base == s.base)));
                        let ex = self.own(e, Some(ret), if busy { None } else { sret })?;
                        self.leave(0);
                        match (ex.v, sret) {
                            (Val::S(o), _) => self.term(Term::Ret(Some(o))),
                            (v, Some(s)) => self.put(s, ret, v),
                            _ => {}
                        }
                        self.term(Term::Ret(None));
                        self.close_scope();
                    }
                }
                self.dead();
            }
            StmtK::Break(name) | StmtK::Continue(name) => {
                let brk = matches!(s.k, StmtK::Break(_));
                let at = match name {
                    Some(n) => self.fb.loops.iter().rposition(|l| l.label == Some(*n)),
                    None => self.fb.loops.len().checked_sub(1),
                };
                let Some(at) = at else {
                    return match name {
                        Some(n) => err_help(pos, format!("no loop around this is called `{n}`"), format!("name one by writing `{n}: for ...` or `{n}: while ...`")),
                        None => err(pos, "this only works inside a loop"),
                    };
                };
                let l = &self.fb.loops[at];
                let (to, scopes, vars) = (if brk { l.brk } else { l.cont }, l.scopes, l.vars);
                self.leave(scopes);
                if brk {
                    if self.fb.reach {
                        let moved = self.fb.moved.clone();
                        self.fb.loops[at].moved_out.extend(moved);
                    }
                } else {
                    self.no_loop_moves(&l_before(self, at), vars)?;
                }
                self.term(Term::Jmp(to));
                self.dead();
            }
        }
        Ok(())
    }
    /// The size of a loop's steps, which may not be 0 or less.
    fn step(&mut self, e: &Expr, ty: Ty) -> Res<O> {
        let ex = self.value(e, Some(ty))?;
        let Val::S(o) = ex.v else { return err(e.pos, "expected a number here") };
        let bad = "the step of a loop must be more than 0";
        if let O::C(c) = o {
            return if self.whole(c, ty) > 0 { Ok(o) } else { err_help(e.pos, bad, "to count down, write `by -1`") };
        }
        let no = self.cmp(if let Tk::Int(_, true) = self.t.k(ty) { Cc::Sle } else { Cc::Ule }, self.t.scalar(ty).unwrap(), o, O::C(0));
        self.cold_if(no, |s| {
            s.panic(e.pos, bad);
            Ok(())
        })?;
        Ok(o)
    }
    /// Tests at the bottom, so each pass takes one jump. `less` compares the
    /// first value with `n`. A step is its size, whether it goes down, and
    /// whether `n` itself is included.
    #[allow(clippy::too_many_arguments)]
    fn count_loop(&mut self, label: Option<Sym>, i: V, t: T, n: O, less: Cc, step: Option<(O, bool, bool)>, body: impl FnOnce(&mut Self) -> Res<()>) -> Res<()> {
        self.fb.changing.insert(i);
        let (b, next, end) = (self.block(), self.block(), self.block());
        let c = self.cmp(less, t, O::V(i), n);
        self.term(Term::Br(c, b, end));
        self.fb.depth += 1;
        self.switch(b);
        self.looped(label, end, next, body)?;
        self.switch(next);
        if let Some((by, down, incl)) = step {
            // What is left is compared before adding, which could overflow.
            let c = if by == O::C(1) && incl {
                self.cmp(Cc::Ne, t, O::V(i), n)
            } else {
                let rest = if down { self.bin(Op::Sub, t, O::V(i), n) } else { self.bin(Op::Sub, t, n, O::V(i)) };
                self.cmp(if incl { Cc::Uge } else { Cc::Ugt }, t, rest, by)
            };
            let go = self.block();
            self.term(Term::Br(c, go, end));
            self.switch(go);
            self.ins(I::Bin(if down { Op::Sub } else { Op::Add }, i, O::V(i), by));
            self.term(Term::Jmp(b));
        } else {
            self.ins(I::Bin(Op::Add, i, O::V(i), O::C(1)));
            let c = self.cmp(less, t, O::V(i), n);
            self.term(Term::Br(c, b, end));
        }
        self.fb.depth -= 1;
        self.switch(end);
        Ok(())
    }
    /// Adds the text of each part to the string at `a`.
    fn append(&mut self, a: Addr, parts: &[Part]) -> Res<()> {
        for p in parts {
            match p {
                Part::Lit(b) => self.push_lit(a, b),
                Part::Expr(e, spec) => {
                    let ex = self.eval(e, None, None)?;
                    self.guard_val(ex);
                    self.fmt_as(a, ex, spec, e.pos)?;
                }
            }
        }
        Ok(())
    }
    /// Can `e` run while variable `v` is being added to? It must not mention
    /// `v`, and nothing in it may change or empty a variable.
    fn apart(&self, e: &Expr, v: usize) -> bool {
        match &e.k {
            ExprK::Int(_) | ExprK::Char(_) | ExprK::Float(_) | ExprK::Bool(_) | ExprK::Str(_) => true,
            ExprK::Name(n, _) => self.find(*n) != Some(v),
            ExprK::Field(b, _) | ExprK::Un(_, b) | ExprK::Cast(b, _) => self.apart(b, v),
            ExprK::Index(a, b) | ExprK::Bin(_, a, b) => self.apart(a, v) && self.apart(b, v),
            ExprK::Slice(b, from, to) => self.apart(b, v) && [from, to].into_iter().flatten().all(|e| self.apart(e, v)),
            ExprK::Call(c, args) => (matches!(c.k, ExprK::Name(..)) || self.apart(c, v)) && args.iter().all(|a| !a.mutable && self.apart(&a.e, v)),
            ExprK::Tuple(items) => items.iter().all(|e| self.apart(e, v)),
            ExprK::Interp(parts) => parts.iter().all(|p| matches!(p, Part::Lit(_)) || matches!(p, Part::Expr(e, _) if self.apart(e, v))),
            _ => false,
        }
    }
    /// `text += "..."` and `text = text + "..."` add to `text` where it is,
    /// without building the new part on its own first.
    fn grow_text(&mut self, op: Option<BinOp>, lhs: &Expr, rhs: &Expr) -> Res<bool> {
        let Some(path) = self.path(lhs) else { return Ok(false) };
        let more = match (op, &rhs.k) {
            (Some(BinOp::Add), _) => rhs,
            (None, ExprK::Bin(BinOp::Add, a, b)) if self.path(a).as_ref() == Some(&path) => b,
            _ => return Ok(false),
        };
        if self.peek(lhs) != Some(STR) || !self.apart(more, path.0) {
            return Ok(false);
        }
        let one;
        let parts = match &more.k {
            ExprK::Interp(p) => p,
            ExprK::Str(b) => {
                one = vec![Part::Lit(b.clone())];
                &one
            }
            // Left to the ordinary path, which checks its type.
            _ if op.is_some() => return Ok(false),
            _ => {
                let more = more.clone();
                self.assign(Some(BinOp::Add), lhs, &more, rhs.pos)?;
                return Ok(true);
            }
        };
        let p = self.place(lhs, true)?;
        let Loc::M(a) = p.loc else { return Ok(false) };
        self.append(a, parts)?;
        Ok(true)
    }
    /// The right side is worked out first, then the place on the left.
    fn assign(&mut self, op: Option<BinOp>, lhs: &Expr, rhs: &Expr, pos: Pos) -> Res<()> {
        // First, because `for _ in ...` makes a variable of that name.
        if matches!(lhs.k, ExprK::Name(n, _) if n.str() == "_") && op.is_none() {
            return self.discard(rhs);
        }
        if !self.is_place(lhs) {
            return match &lhs.k {
                ExprK::Name(n, _) => err_help(lhs.pos, format!("unknown variable `{n}`"), format!("create it with `var {n} = ...`")),
                _ => err(lhs.pos, "only variables and parts of them can be assigned"),
            };
        }
        if self.grow_text(op, lhs, rhs)? {
            return Ok(());
        }
        let want = self.peek(lhs);
        if let Some(op) = op {
            let shift = matches!(op, BinOp::Shl | BinOp::Shr);
            let want = want.map(|w| self.unboxed(w));
            let other = want.and_then(|w| self.op_hint(op, 0, w, rhs.untyped));
            let r = self.eval(rhs, if shift { other } else { other.or(want) }, None)?;
            let r = self.open(r);
            let locks = self.fb.locks.len();
            let v = match r.v {
                Val::S(o) => Val::S(self.snap(o)),
                Val::M(..) => {
                    let root = self.root(rhs);
                    self.lock(root, false);
                    Val::M(self.hold(r), false)
                }
                v => v,
            };
            let r = Ex { ty: r.ty, v };
            let p = self.place(lhs, true)?;
            let p = self.open_place(p);
            self.fb.locks.truncate(locks);
            if let (STR, STR, BinOp::Add, Loc::M(a), Val::M(b, _)) = (p.ty, r.ty, op, p.loc, r.v) {
                let (a, b) = (self.lea(a), self.lea(b));
                let f = self.std_fn("push_str");
                self.ins(I::Call(None, f, vec![a, b]));
                return Ok(());
            }
            let l = self.read(&p);
            let v = self.binop(op, l, r, pos, rhs.pos)?;
            self.same(p.ty, v.ty, pos)?;
            if let Loc::M(a) = p.loc {
                self.drop_at(a, p.ty);
            }
            self.write(&p, v.v);
            return Ok(());
        }
        self.fb.spent = self.spent_by(lhs, rhs);
        let ex = self.value(rhs, want)?;
        self.fb.spent = None;
        if let Some((v, path)) = self.path(lhs) {
            self.unlocked(v, &path, true, lhs.pos)?;
            self.fb.moved.retain(|(w, m), _| *w != v || !m.starts_with(&path));
        }
        let g = self.guard_val(ex);
        let p = self.place(lhs, true)?;
        self.unguard(g);
        if let Loc::M(a) = p.loc {
            self.drop_at(a, p.ty);
        }
        self.write(&p, ex.v);
        Ok(())
    }
}

fn l_before(l: &Lower, at: usize) -> Moved {
    l.fb.loops[at].before.clone()
}

fn widen(c: i64, t: T, signed: bool) -> i64 {
    match (t, signed) {
        (T::I8, true) => c as i8 as i64,
        (T::I8, false) => c as u8 as i64,
        (T::I16, true) => c as i16 as i64,
        (T::I16, false) => c as u16 as i64,
        (T::I32, true) => c as i32 as i64,
        (T::I32, false) => c as u32 as i64,
        _ => c,
    }
}
/// Constants are kept sign-extended from their own width.
fn narrow(c: i64, t: T) -> i64 {
    widen(c, t, true)
}

/// Keeps only functions reachable from the entry point, and renumbers calls.
fn prune(m: &mut Module) {
    let mut to = vec![u32::MAX; m.funcs.len()];
    let shown = m.kind != Kind::Program || m.os == Os::Wasm;
    let roots = |i: &u32| *i == m.main || shown && m.funcs[*i as usize].export;
    let mut keep: Vec<u32> = (0..m.funcs.len() as u32).filter(roots).collect();
    keep.iter().enumerate().for_each(|(i, f)| to[*f as usize] = i as u32);
    for (_, r) in &mut m.relocs {
        if let Rel::Fn(f) = r {
            if to[*f as usize] == u32::MAX {
                to[*f as usize] = keep.len() as u32;
                keep.push(*f);
            }
            *f = to[*f as usize];
        }
    }
    let mut i = 0;
    while i < keep.len() {
        let f = &mut m.funcs[keep[i] as usize];
        for b in f.order.clone() {
            for x in &mut f.blocks[b as usize].ins {
                if let I::Call(_, c, _) | I::FnAddr(_, c) = x {
                    if to[*c as usize] == u32::MAX {
                        to[*c as usize] = keep.len() as u32;
                        keep.push(*c);
                    }
                    *c = to[*c as usize];
                }
            }
        }
        i += 1;
    }
    let mut old: Vec<Option<Func>> = std::mem::take(&mut m.funcs).into_iter().map(Some).collect();
    m.funcs = keep.iter().map(|k| old[*k as usize].take().unwrap()).collect();
    m.main = to.get(m.main as usize).copied().unwrap_or(u32::MAX);
}
