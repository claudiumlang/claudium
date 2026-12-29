//! Functions as values: closures, what they capture, and calls through them.
//!
//! Every function used as a value is compiled with one extra last parameter:
//! the address of what it captured. A closure written directly as an argument
//! for a `fn` parameter borrows the variables it uses, so its captures are
//! their addresses, on the caller's stack. Any other closure owns its captures,
//! in a block of memory that is freed with it.
use super::*;

/// Captures start this far into an owned block: its size, the function that
/// frees them, the function that copies them.
pub(super) const HEAD: u32 = 24;
/// Closures passed on inside closures, this deep, stop getting their own
/// version of the function they are passed to. Recursion would never end.
const DEEP: u32 = 4;

/// What is known about a closure's type before looking at it.
#[derive(Default)]
pub(super) struct Hint {
    params: Vec<Option<Ty>>,
    ret: Option<Ty>,
}
pub(super) struct Used {
    name: Sym,
    ty: Ty,
    wrote: bool,
    by_value: bool,
}
pub(super) struct Clo {
    pub id: u32,
    pub sig: Ty,
    pub used: Vec<Used>,
}
/// What a call goes to.
pub(super) enum Callee {
    /// A compiled function, and what it captured.
    Code(u32, O),
    /// A function value in memory.
    Value(Addr),
}

impl Lower {
    pub(super) fn sig(&self, t: Ty) -> (Vec<(Mode, Ty)>, Ty) {
        match self.t.k(t) {
            Tk::Sig(a, r) => (a.clone(), *r),
            _ => unreachable!(),
        }
    }
    pub(super) fn hint(&self, want: Option<Ty>) -> Hint {
        match want.map(|w| self.t.k(w)) {
            Some(Tk::Sig(a, r)) => Hint { params: a.iter().map(|a| Some(a.1)).collect(), ret: Some(*r) },
            _ => Hint::default(),
        }
    }
    /// The same from a declared type whose type parameters may be open.
    pub(super) fn open_hint(&mut self, te: &TyE, file: u32, names: &[Sym], got: &[(Sym, Ty)]) -> Res<Hint> {
        let TyK::Fn(pa, pr, _) = &te.k else { return Ok(Hint::default()) };
        let got = got.to_vec();
        Ok(Hint {
            params: pa.iter().map(|(_, t)| self.param_ty(t, file, names, &got)).collect::<Res<_>>()?,
            ret: self.param_ty(pr, file, names, &got)?,
        })
    }

    /// Compiles a closure's body. Variables of the function around it are
    /// found by name, and those it used are listed in the result.
    pub(super) fn closure(&mut self, c: &Closure, hint: &Hint, borrow: bool, pos: Pos) -> Res<Clo> {
        if !hint.params.is_empty() && hint.params.len() != c.params.len() {
            return err(pos, format!("this function must take {}, not {}", plural(hint.params.len(), "parameter"), c.params.len()));
        }
        let mut ps = vec![];
        for (i, (p, n, m, te)) in c.params.iter().enumerate() {
            let ty = match (te, hint.params.get(i).copied().flatten()) {
                (Some(te), _) => self.ty(te)?,
                (None, Some(t)) => t,
                (None, None) => return err_help(*p, format!("cannot tell what type `{n}` is"), format!("write it: `{n}: i64`")),
            };
            self.t.value_ty(ty, *p)?;
            ps.push((*m, ty));
        }
        let ret = match &c.ret {
            Some(te) => self.ty(te)?,
            None => match hint.ret {
                Some(r) => r,
                None => self.closure_body(c, &ps, None, borrow, pos)?.1,
            },
        };
        Ok(self.closure_body(c, &ps, Some(ret), borrow, pos)?.0)
    }
    /// With `ret` unknown, only finds out what the body gives.
    fn closure_body(&mut self, c: &Closure, ps: &[(Mode, Ty)], ret: Option<Ty>, borrow: bool, pos: Pos) -> Res<(Clo, Ty)> {
        let probe = ret.is_none();
        if self.fb.probes > 5 {
            return err_help(pos, "cannot tell what this function returns", "write it: `fn(...) -> i64 { ... }`");
        }
        let id = self.sigs.len() as u32;
        let ptys: Vec<Ty> = ps.iter().map(|p| p.1).collect();
        self.sigs.push(Rc::new(Sig { ptys: ptys.clone(), ret: ret.unwrap_or(UNIT) }));
        self.m.funcs.push(Func { name: format!("closure.{id}"), ..Func::default() });
        let (file, gen) = (self.fb.file, self.fb.gen.clone());
        let outer = std::mem::take(&mut self.fb);
        self.begin(file, gen, ret.unwrap_or(UNIT));
        self.fb.closure = true;
        self.fb.probe = probe;
        self.fb.probes = outer.probes + probe as u32;
        self.fb.stored = !borrow;
        // Every visible variable could be used. The names in between are hidden.
        let mut names: Vec<(Sym, usize)> = vec![];
        for x in outer.names.iter().rev() {
            if !names.iter().any(|n| n.0 == x.0) {
                names.push(*x);
            }
        }
        for (name, v) in names {
            let var = &outer.vars[v];
            self.fb.pos = var.pos;
            if let Tk::Fn(..) = self.t.k(var.ty) {
                self.declare(name, var.ty, Loc::None, false, false);
                continue;
            }
            let changes = borrow && var.mutable;
            let scalar = self.t.scalar(var.ty).filter(|_| !changes);
            let reg = self.v(scalar.unwrap_or(T::I64));
            self.declare(name, var.ty, if scalar.is_some() { Loc::V(reg) } else { Loc::M(Addr::v(reg)) }, changes, false);
            self.fb.vars.last_mut().unwrap().cap = Some(self.fb.caps.len());
            self.fb.caps.push(Cap { name, ty: var.ty, reg, by_value: scalar.is_some(), used: Cell::new(false), wrote: false });
        }
        self.fb.pos = Pos::default();
        let list: Vec<(Pos, Sym, Mode)> = c.params.iter().map(|p| (p.0, p.1, p.2)).collect();
        self.take_params(&list, &ptys);
        let env = self.param(T::I64, PAttr::Plain);
        let found = if probe {
            let r = self.block_ex(&c.body, None, None, false);
            r.map(|ex| ex.ty)
        } else {
            self.whole_body(&c.body, "this function").map(|_| UNIT)
        };
        // Fetch what was used, before everything else.
        let caps = std::mem::take(&mut self.fb.caps);
        let used: Vec<&Cap> = caps.iter().filter(|c| c.used.get()).collect();
        let used_marks: Vec<bool> = caps.iter().map(|c| c.used.get()).collect();
        let mut first = vec![];
        if borrow {
            for (i, c) in used.iter().enumerate() {
                first.push(I::Load(c.reg, Addr::v(env).plus(i as u32 * 8)));
            }
        } else if !used.is_empty() && found.is_ok() {
            let t = self.captures(used.iter().map(|c| c.ty).collect());
            for (c, f) in used.iter().zip(&self.t.fields(t).list) {
                let a = Addr::v(env).plus(HEAD + f.2);
                first.push(if c.by_value { I::Load(c.reg, a) } else { I::Lea(c.reg, a) });
            }
        }
        // What it only reads stays the same while it runs. LLVM cannot see that behind an address
        // from the table, and would read lengths again after each change of any list.
        if self.m.optimized && !self.m.vars {
            for c in used.iter().filter(|c| !c.by_value && !c.wrote) {
                let Some(at) = first.iter().position(|i| i.def() == Some(c.reg)) else { continue };
                if self.t.scalar(c.ty).is_some() || matches!(self.t.k(c.ty), Tk::Str | Tk::List(_)) {
                    let (l, from) = (self.t.layout(c.ty), self.v(T::I64));
                    let own = self.slot_of(l.size, l.align);
                    if let I::Load(d, _) | I::Lea(d, _) = &mut first[at] {
                        *d = from;
                    }
                    first.extend([I::Copy(own, Addr::v(from), l.size), I::Lea(c.reg, own)]);
                }
            }
        }
        let entry = self.fb.f.order[0] as usize;
        self.show_captures(entry as B, first.len() as u32, &used_marks, pos);
        self.fb.f.blocks[entry].ins.splice(0..0, first);
        if probe {
            self.m.funcs[id as usize].name = format!("probe.{id}");
        } else {
            self.finish(id);
        }
        self.fb = outer;
        let found = found?;
        let used = used.iter().map(|c| Used { name: c.name, ty: c.ty, wrote: c.wrote, by_value: c.by_value }).collect();
        let sig = self.t.id(Tk::Sig(ps.to_vec(), ret.unwrap_or(found)));
        Ok((Clo { id, sig, used }, found))
    }
    fn captures(&mut self, tys: Vec<Ty>) -> Ty {
        self.t.id(Tk::Tuple(tys))
    }

    /// A closure that owns what it uses, as a value.
    pub(super) fn closure_value(&mut self, c: &Closure, hint: &Hint, dst: Option<Addr>, pos: Pos) -> Res<Ex> {
        let clo = self.closure(c, hint, false, pos)?;
        for u in &clo.used {
            if let Tk::Code(..) = self.t.k(u.ty) {
                return self.not_storable(u.name, pos);
            }
        }
        let a = dst.unwrap_or_else(|| self.slot(clo.sig));
        if clo.used.is_empty() {
            self.store_fn(a, clo.id, O::C(0));
            return Ok(Ex { ty: clo.sig, v: Val::M(a, true) });
        }
        let t = self.captures(clo.used.iter().map(|u| u.ty).collect());
        let l = self.t.layout(t);
        let size = O::C((HEAD + l.size) as i64);
        let p = self.std_call("__alloc", &[size]);
        let block = Addr::v(self.reg(T::I64, p));
        for (u, f) in clo.used.iter().zip(&self.t.fields(t).list) {
            self.into(&Expr::new(pos, ExprK::Name(u.name, vec![])), f.1, block.plus(HEAD + f.2))?;
        }
        let whole = |t: &Types, x: Ty| matches!(t.k(x), Tk::Struct(d, _) if t.structs[*d as usize].0.drop.is_some() && t.structs[*d as usize].0.copy.is_none());
        let free = if l.copy { O::C(0) } else { self.glue_addr(Glue::Drop, t) };
        let copy = if l.copy {
            O::C(0)
        } else if self.t.inside(t, &whole).is_some() {
            O::C(-1)
        } else {
            self.glue_addr(Glue::Copy, t)
        };
        for (o, v) in [(0, size), (8, free), (16, copy)] {
            self.ins(I::Store(T::I64, block.plus(o), v));
        }
        self.store_fn(a, clo.id, p);
        Ok(Ex { ty: clo.sig, v: Val::M(a, true) })
    }
    fn not_storable<X>(&self, n: Sym, pos: Pos) -> Res<X> {
        err_help(
            pos,
            format!("`{n}` was only lent to this function, so it cannot be kept"),
            format!("declare the parameter as `move {n}: fn(...)`"),
        )
    }
    fn glue_addr(&mut self, g: Glue, t: Ty) -> O {
        let f = self.glue(g, t);
        self.fn_addr(f)
    }
    pub(super) fn fn_addr(&mut self, f: u32) -> O {
        let d = self.v(T::I64);
        self.ins(I::FnAddr(d, f));
        O::V(d)
    }
    fn store_fn(&mut self, a: Addr, id: u32, env: O) {
        let code = self.fn_addr(id);
        self.ins(I::Store(T::I64, a, code));
        self.ins(I::Store(T::I64, a.plus(8), env));
    }

    /// Turns the name of a function into a value.
    pub(super) fn fn_value(&mut self, ex: Ex, want: Option<Ty>, dst: Option<Addr>, pos: Pos) -> Res<Ex> {
        let d = match *self.t.k(ex.ty) {
            Tk::Fn(d, _) => d,
            _ => return err_help(pos, "this function was only lent here, so it cannot be kept", "declare the parameter with `move`"),
        };
        let (decl, file) = self.t.fns[d as usize].clone();
        let mut got = vec![];
        if let Some(Tk::Sig(a, r)) = want.map(|w| self.t.k(w).clone()) {
            for (p, t) in decl.params.iter().zip(&a) {
                self.t.unify(&p.ty, t.1, file, &decl.generics, &mut got);
            }
            self.t.unify(&decl.ret, r, file, &decl.generics, &mut got);
        }
        let targs = self.finish_args(&decl.generics, &got, decl.name, pos)?;
        self.check_bounds(d, &targs, pos)?;
        let (f, sig) = self.plain_instance(d, targs)?;
        let id = self.wrapped(f, sig, false);
        let a = dst.unwrap_or_else(|| self.slot(sig));
        self.store_fn(a, id, O::C(0));
        Ok(Ex { ty: sig, v: Val::M(a, true) })
    }
    /// The version of a function whose parameters have exactly their declared
    /// types, and its type as a value.
    pub(super) fn plain_instance(&mut self, d: u32, targs: Vec<Ty>) -> Res<(u32, Ty)> {
        let (decl, file) = self.t.fns[d as usize].clone();
        let env = Env { file, gen: Rc::new(decl.generics.iter().copied().zip(targs.iter().copied()).collect()) };
        let ptys = decl.params.iter().map(|p| self.t.resolve(&p.ty, &env)).collect::<Res<Vec<Ty>>>()?;
        let f = self.instance(d, targs, ptys.clone())?;
        let ret = self.sigs[f as usize].ret;
        let sig = self.t.id(Tk::Sig(decl.params.iter().map(|p| p.mode).zip(ptys).collect(), ret));
        Ok((f, sig))
    }
    /// How an argument travels: its register type, and whether it is an address.
    fn way(&self, m: Mode, t: Ty) -> (T, bool) {
        match self.t.scalar(t) {
            Some(s) if m != Mode::Mut => (s, false),
            _ => (T::I64, true),
        }
    }
    /// Whether C expects such a result widened to 32 bits, which our own functions do not do.
    pub(super) fn narrow(&self, ret: Ty) -> bool {
        matches!(self.t.scalar(ret), Some(T::I8 | T::I16))
    }
    /// A version of `f` that takes, and ignores, the address of captures. Or one for C,
    /// which makes sure that the thread has a state, and widens a small result.
    fn wrapped(&mut self, f: u32, sig: Ty, for_c: bool) -> u32 {
        if let Some(&i) = self.ids.get(&Key::Wrap(f, for_c)) {
            return i;
        }
        let (ps, ret) = self.sig(sig);
        let id = self.sigs.len() as u32;
        self.ids.insert(Key::Wrap(f, for_c), id);
        self.sigs.push(self.sigs[f as usize].clone());
        self.m.funcs.push(Func { name: format!("as_value.{id}"), ..Func::default() });
        let outer = std::mem::take(&mut self.fb);
        let widen = for_c && self.narrow(ret);
        self.begin(outer.file, Rc::default(), if widen { I32 } else { ret });
        let mut ops: Vec<O> = self.fb.sret.map(|a| self.lea(a)).into_iter().collect();
        for (m, t) in ps {
            let (r, _) = self.way(m, t);
            let a = self.attr(m, t);
            ops.push(O::V(self.param(r, a)));
        }
        if !for_c {
            self.param(T::I64, PAttr::Plain);
        } else if self.m.threads {
            self.std_call("__enter_lib", &[]);
        }
        let r = self.t.scalar(ret).map(|t| self.v(t));
        self.ins(I::Call(r, f, ops));
        let r = r.map(|r| if widen { self.cast(ret, I32, O::V(r), Pos::default()).unwrap() } else { O::V(r) });
        self.term(if ret == NEVER { Term::Unreachable } else { Term::Ret(r) });
        self.finish(id);
        self.fb = outer;
        id
    }

    /// Puts the addresses of what a closure uses on the stack, for a call.
    fn lend(&mut self, clo: &Clo, back: &mut Vec<(Place, Addr)>, pos: Pos) -> Res<O> {
        if clo.used.is_empty() {
            return Ok(O::C(0));
        }
        let env = self.slot_of(8 * clo.used.len() as u32, 8);
        for (i, u) in clo.used.iter().enumerate() {
            let at = env.plus(i as u32 * 8);
            let e = Expr::new(pos, ExprK::Name(u.name, vec![]));
            if u.by_value {
                let v = self.eval(&e, None, None)?.v;
                self.put(at, u.ty, v);
            } else {
                let p = self.place(&e, u.wrote)?;
                self.lock(p.root.clone(), u.wrote);
                let a = self.addressable(p, u.wrote, back);
                let a = self.lea(a);
                self.ins(I::Store(T::I64, at, a));
            }
        }
        Ok(self.lea(env))
    }
    /// A closure as argument for a `fn` parameter: its type and value.
    pub(super) fn lend_closure(&mut self, clo: &Clo, par: bool, back: &mut Vec<(Place, Addr)>, pos: Pos) -> Res<(Ty, O)> {
        let mut depth = 0;
        let mut writes = clo.used.iter().find(|u| u.wrote).map(|u| u.name);
        for u in &clo.used {
            if let Tk::Code(f, _) = *self.t.k(u.ty) {
                let (d, w) = self.closures[&f];
                depth = depth.max(d);
                writes = writes.or(if w { Some(u.name) } else { None });
            }
        }
        if let (Some(n), true) = (writes, par) {
            return self.races(n, pos);
        }
        let env = self.lend(clo, back, pos)?;
        if depth < DEEP {
            self.closures.insert(clo.id, (depth + 1, writes.is_some()));
            return Ok((self.t.id(Tk::Code(clo.id, clo.sig)), env));
        }
        if writes.is_some() {
            return err_help(pos, "functions that change variables are passed on too many times here", "give the called function a `move` parameter, or return the change");
        }
        let a = self.slot(clo.sig);
        self.store_fn(a, clo.id, env);
        Ok((clo.sig, self.lea(a)))
    }
    fn races<X>(&self, n: Sym, pos: Pos) -> Res<X> {
        err_help(
            pos,
            format!("this function changes `{n}`, but it may run on several threads at once"),
            "return a result instead, or keep the value in a `Shared`",
        )
    }
    /// May a function that was passed to us be passed on to a `par fn`?
    pub(super) fn check_par(&self, ty: Ty, n: Sym, pos: Pos) -> Res<()> {
        match self.t.k(ty) {
            Tk::Code(f, _) if self.closures[f].1 => self.races(n, pos),
            _ => Ok(()),
        }
    }

    // ---- calls ----

    /// The function value an expression gives, if it is one.
    pub(super) fn callee(&mut self, c: &Expr) -> Res<Option<(Ty, Callee)>> {
        if let ExprK::Name(n, _) = &c.k {
            let Some(v) = self.find(*n) else { return Ok(None) };
            let (ty, loc) = (self.fb.vars[v].ty, self.fb.vars[v].loc);
            if let (&Tk::Code(f, sig), Loc::V(env)) = (self.t.k(ty), loc) {
                return Ok(Some((sig, Callee::Code(f, O::V(env)))));
            }
            if let Tk::Fn(..) = self.t.k(ty) {
                return Ok(None);
            }
        }
        if self.is_place(c) && !self.peek(c).is_some_and(|t| matches!(self.t.k(t), Tk::Sig(..))) {
            return Ok(None);
        }
        let p = self.place(c, false)?;
        match (self.t.k(p.ty), p.loc) {
            (Tk::Sig(..), Loc::M(a)) => {
                self.lock(p.root, false);
                Ok(Some((p.ty, Callee::Value(a))))
            }
            _ => Ok(None),
        }
    }
    /// Checks how one argument is written against the parameter's mode.
    pub(super) fn arg_mode(&self, a: &Arg, m: Mode, what: &str) -> Res<()> {
        if a.mutable && m != Mode::Mut {
            return err(a.e.pos, format!("{what} does not change this argument; remove `mut`"));
        }
        if !a.mutable && m == Mode::Mut {
            return err_help(a.e.pos, format!("{what} changes this argument"), "write `mut` before it to allow that");
        }
        Ok(())
    }
    /// A borrowed argument: its type and address. Changes to values without an
    /// address of their own are noted in `back`.
    pub(super) fn borrow(&mut self, e: &Expr, write: bool, back: &mut Vec<(Place, Addr)>) -> Res<(Ty, O)> {
        let pl = if self.is_view(e) {
            if write {
                return err_help(e.pos, "a slice cannot be changed", "pass the whole list and the positions");
            }
            let ex = self.eval(e, None, None)?;
            Place { ty: ex.ty, loc: Loc::M(self.hold(ex)), root: self.root(e) }
        } else {
            self.place(e, write)?
        };
        self.lock(pl.root.clone(), write);
        let ty = pl.ty;
        let at = self.addressable(pl, write, back);
        Ok((ty, self.lea(at)))
    }
    /// Calls a function value. `locks` is from before it was looked up.
    pub(super) fn call_value(&mut self, sig: Ty, to: Callee, args: &[Arg], dst: Option<Addr>, locks: usize, pos: Pos) -> Res<Ex> {
        let (ps, ret) = self.sig(sig);
        if args.len() != ps.len() {
            return err(pos, format!("this function takes {}, found {}", plural(ps.len(), "argument"), args.len()));
        }
        let mut vals = vec![O::C(0); args.len()];
        let (mut late, mut guards, mut back): (Vec<(usize, Ty)>, _, _) = (vec![], vec![], vec![]);
        let busy = args.iter().any(|a| !plain(&a.e));
        for (i, (a, &(m, ty))) in args.iter().zip(&ps).enumerate() {
            self.arg_mode(a, m, "this function")?;
            if m == Mode::Mut || (m == Mode::Read && self.t.scalar(ty).is_none() && (self.is_view(&a.e) || self.is_place(&a.e))) {
                let seen = self.peek(&a.e).map_or(ty, |t| self.seen_as(ty, t));
                late.push((i, seen));
                if busy {
                    self.positions(&a.e, true)?;
                }
                continue;
            }
            self.fb.brief = m == Mode::Read && matches!(a.e.k, ExprK::List(_));
            let ex = self.value(&a.e, Some(ty))?;
            if ex.ty == NEVER {
                return Ok(ex);
            }
            let g = self.guard_val(ex);
            if m == Mode::Move {
                guards.push(g);
            }
            vals[i] = match ex.v {
                Val::S(o) => o,
                Val::M(at, _) => self.lea(at),
                Val::None => return err(a.e.pos, "this has no value"),
            };
        }
        for (i, seen) in late {
            let a = &args[i];
            if let Some(&Tk::Code(f, s)) = self.peek(&a.e).map(|t| self.t.k(t)) {
                if self.closures[&f].1 {
                    return err_help(a.e.pos, "this function changes variables of its caller, so only a named function can take it", "return the change instead");
                }
                self.same(ps[i].1, s, a.e.pos)?;
                vals[i] = self.lent_value(&a.e)?;
                continue;
            }
            let (ty, o) = self.lend_to(&a.e, a.mutable, seen, Some(ps[i].1), &mut back)?;
            self.same(ps[i].1, ty, a.e.pos)?;
            vals[i] = o;
        }
        let r = self.t.scalar(ret).map(|t| self.v(t));
        let mut ops = vec![];
        let mut v = r.map_or(Val::None, |r| Val::S(O::V(r)));
        if r.is_none() && ret != UNIT && ret != NEVER {
            let a = dst.unwrap_or_else(|| self.slot(ret));
            ops.push((self.lea(a), T::I64, true));
            v = Val::M(a, true);
        }
        for (o, (m, t)) in vals.into_iter().zip(ps) {
            let (t, ptr) = self.way(m, t);
            ops.push((o, t, ptr));
        }
        guards.into_iter().for_each(|g| self.unguard(g));
        match to {
            Callee::Code(f, env) => {
                let ops = ops.into_iter().map(|o| o.0).chain([env]).collect();
                self.ins(I::Call(r, f, ops));
            }
            Callee::Value(a) => {
                let (code, env) = (self.load(T::I64, a), self.load(T::I64, a.plus(8)));
                ops.push((env, T::I64, false));
                let code = self.reg(T::I64, code);
                self.ins(I::CallPtr(r, code, ops));
            }
        }
        self.after_call(ret, locks, back);
        Ok(Ex { ty: ret, v })
    }

    // ---- for libraries ----

    /// A function's own address, for C to call.
    pub(super) fn callback(&mut self, e: &Expr, want: Option<Ty>) -> Res<(Ty, O)> {
        let (f, sig) = match &e.k {
            ExprK::Closure(c) => {
                let hint = self.hint(want);
                let clo = self.closure(c, &hint, false, e.pos)?;
                if let Some(u) = clo.used.first() {
                    return err_help(e.pos, format!("a function given to C cannot use `{}` from around it", u.name), "C can pass one address of your choice to most callbacks");
                }
                (clo.id, clo.sig)
            }
            ExprK::Name(n, targs) => {
                let ex = self.name(*n, targs, None, None, e.pos)?;
                let Tk::Fn(d, _) = *self.t.k(ex.ty) else { return err(e.pos, format!("`{n}` is not a function")) };
                if !self.t.fns[d as usize].0.generics.is_empty() {
                    return err_help(e.pos, "a function given to C cannot have type parameters", "wrap it in one that has fixed types");
                }
                self.plain_instance(d, vec![])?
            }
            _ => return err(e.pos, "expected the name of a function"),
        };
        let (ps, ret) = self.sig(sig);
        let ok = |t: &Types, x: Ty| t.scalar(x).is_some() || matches!(t.k(x), Tk::Struct(..) | Tk::Array(..) | Tk::Lanes(..));
        if let Some(p) = ps.iter().find(|p| p.0 == Mode::Move && self.t.scalar(p.1).is_none() || !ok(&self.t, p.1)) {
            return err_help(e.pos, format!("C cannot pass {} to this function", self.t.name(p.1)), "use numbers, `ptr`, or structs that are borrowed or `mut`");
        }
        if self.t.scalar(ret).is_none() && ret != UNIT && ret != NEVER {
            return err(e.pos, format!("C cannot receive {} from this function", self.t.name(ret)));
        }
        // C may have threads that we know nothing about.
        let f = if self.m.threads || self.narrow(ret) { self.wrapped(f, sig, true) } else { f };
        Ok((sig, self.fn_addr(f)))
    }
    /// The address of a function value that lives at least until the statement
    /// ends, whatever way the function was passed to us.
    pub(super) fn lent_value(&mut self, e: &Expr) -> Res<O> {
        if let ExprK::Name(n, _) = &e.k {
            if let Some(v) = self.find(*n) {
                let (ty, loc) = (self.fb.vars[v].ty, self.fb.vars[v].loc);
                match (self.t.k(ty).clone(), loc) {
                    (Tk::Code(f, sig), Loc::V(env)) => {
                        let a = self.slot(sig);
                        self.store_fn(a, f, O::V(env));
                        return Ok(self.lea(a));
                    }
                    (Tk::Fn(..), _) => {
                        let ex = self.fn_value(Ex { ty, v: Val::None }, None, None, e.pos)?;
                        let a = self.hold(ex);
                        return Ok(self.lea(a));
                    }
                    _ => {}
                }
            }
        }
        match self.place(e, false)?.loc {
            Loc::M(a) => Ok(self.lea(a)),
            _ => err(e.pos, "this has no address"),
        }
    }

    // ---- freeing and copying ----

    /// Bodies of the functions that free and copy a function value.
    pub(super) fn fn_glue(&mut self, g: Glue, aa: Addr, ba: Addr) -> Res<()> {
        let from = if g == Glue::Copy { ba } else { aa };
        let env = self.load(T::I64, from.plus(8));
        let has = self.cmp(Cc::Ne, T::I64, env, O::C(0));
        if g == Glue::Copy {
            self.ins(I::Copy(aa, ba, 16));
        }
        self.when(has, |s| {
            let block = Addr::v(s.reg(T::I64, env));
            let size = s.load(T::I64, block);
            let inner = s.lea(block.plus(HEAD));
            let how = s.load(T::I64, block.plus(if g == Glue::Copy { 16 } else { 8 }));
            let special = s.cmp(Cc::Ne, T::I64, how, O::C(0));
            let how = s.reg(T::I64, how);
            if g == Glue::Drop {
                s.when(special, |s| {
                    s.ins(I::CallPtr(None, how, vec![(inner, T::I64, true)]));
                    Ok(())
                })?;
                s.std_call("__free", &[env, size]);
                return Ok(());
            }
            let never = s.cmp(Cc::Eq, T::I64, O::V(how), O::C(-1));
            s.cold_if(never, |s| {
                s.std_call("__no_copy", &[]);
                Ok(())
            })?;
            let new = s.std_call("__alloc", &[size]);
            s.ins(I::MemCpy(new, env, size));
            s.ins(I::Store(T::I64, aa.plus(8), new));
            s.when(special, |s| {
                let to = s.bin(Op::Add, T::I64, new, O::C(HEAD as i64));
                s.ins(I::CallPtr(None, how, vec![(to, T::I64, true), (inner, T::I64, true)]));
                Ok(())
            })
        })
    }
}
