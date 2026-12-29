//! Building values and calling functions: literals, generics, built-ins, C.
use super::*;

type Bound = Vec<(Sym, Ty)>;

/// So many bytes a list may take on the stack.
const BRIEF: u64 = 1024;

/// What `Lower::builtin` knows.
const BUILTINS: [&str; 10] = ["len", "address", "copy", "replace", "print", "write", "eprint", "panic", "assert", "unwrap"];

impl Lower {
    // ---- literals ----

    pub(super) fn list_lit(&mut self, items: &[Expr], want: Option<Ty>, dst: Option<Addr>, pos: Pos) -> Res<Ex> {
        let brief = std::mem::take(&mut self.fb.brief);
        if let Some((ty, &(Tk::Array(et, n) | Tk::Lanes(et, n)))) = want.map(|w| (w, self.t.k(w))) {
            if items.len() as u64 != n {
                return err(pos, format!("expected {}, found {}", plural(n as usize, "item"), items.len()));
            }
            let a = dst.unwrap_or_else(|| self.slot(ty));
            let size = self.t.layout(et).size;
            let mut gs = vec![];
            for (i, x) in items.iter().enumerate() {
                let at = a.plus(i as u32 * size);
                self.into(x, et, at)?;
                gs.push(self.guard(at, et));
            }
            gs.into_iter().for_each(|g| self.unguard(g));
            return Ok(Ex { ty, v: Val::M(a, true) });
        }
        let mut ty = want.filter(|w| matches!(self.t.k(*w), Tk::List(_) | Tk::Soa(_)));
        let mut first = None;
        let (block, start) = (self.fb.cur, self.fb.f.blocks[self.fb.cur as usize].ins.len());
        if ty.is_none() {
            let Some(x) = items.first() else {
                return err_help(pos, "cannot tell what this empty list holds", "write the type: `var xs: [i64] = []`");
            };
            let ex = self.value(x, None)?;
            self.t.value_ty(ex.ty, x.pos)?;
            ty = Some(self.t.id(Tk::List(ex.ty)));
            first = Some((ex, self.guard_val(ex)));
        }
        let ty = ty.unwrap();
        let et = self.elem(ty).unwrap();
        let a = self.slot(ty);
        self.ins(I::Zero(a, 24));
        if items.is_empty() {
            return Ok(Ex { ty, v: Val::M(a, true) });
        }
        let l = self.t.layout(et);
        if brief && items.len() as u64 * l.size as u64 <= BRIEF && matches!(self.t.k(ty), Tk::List(_)) {
            // Only lent until the statement ends, so the items can be here on the stack.
            // Capacity 0 says that their place is not to be freed; they are dropped as usual.
            let all = self.t.id(Tk::Array(et, items.len() as u64));
            let at = self.slot(all);
            let mut gs = vec![];
            for (i, x) in items.iter().enumerate() {
                let to = at.plus(i as u32 * l.size);
                match first.take() {
                    Some((ex, g)) => {
                        self.unguard(g);
                        self.put(to, et, ex.v);
                    }
                    None => self.into(x, et, to)?,
                }
                gs.push(self.guard(to, et));
            }
            gs.into_iter().for_each(|g| self.unguard(g));
            let ready = if block == self.fb.cur { self.still(start, at, et, items.len() as u32 * l.size) } else { None };
            let p = match ready {
                Some(data) => {
                    self.ins(I::Zero(a, 24));
                    let p = self.v(T::I64);
                    self.ins(I::Data(p, data));
                    O::V(p)
                }
                None => self.lea(at),
            };
            self.ins(I::Store(T::I64, a, p));
            self.ins(I::Store(T::I64, a.plus(8), O::C(items.len() as i64)));
            return Ok(Ex { ty, v: Val::M(a, true) });
        }
        let g = self.guard(a, ty);
        // Capacity is a multiple of 8 so that `soa` fields stay aligned.
        let cap = (items.len() as i64 + 7) & !7;
        let size = self.item_size(ty) as i64;
        let p = self.std_call("__alloc", &[O::C(cap * size)]);
        self.ins(I::Store(T::I64, a, p));
        self.ins(I::Store(T::I64, a.plus(16), O::C(cap)));
        for (i, x) in items.iter().enumerate() {
            let ex = match first.take() {
                Some((ex, g)) => {
                    self.unguard(g);
                    ex
                }
                None => self.value(x, Some(et))?,
            };
            let at = self.item(Place { ty, loc: Loc::M(a), root: None }, O::C(i as i64), None)?;
            self.write(&at, ex.v);
            self.ins(I::Store(T::I64, a.plus(8), O::C(i as i64 + 1)));
        }
        self.unguard(g);
        Ok(Ex { ty, v: Val::M(a, true) })
    }

    pub(super) fn struct_lit(&mut self, n: Sym, targs: &[TyE], vals: &[(Pos, Sym, Expr)], want: Option<Ty>, dst: Option<Addr>, pos: Pos) -> Res<Ex> {
        let Some(Def::Struct(d)) = self.t.lookup(self.fb.file, n, pos)? else {
            return Err(self.t.unknown("struct", n, self.fb.file, pos, &[]));
        };
        let (decl, file) = self.t.structs[d as usize].clone();
        if let Some((_, f, e)) = vals.iter().find(|(_, f, _)| !decl.fields.iter().any(|x| x.0 == *f)) {
            let l = decl.fields.iter().map(|f| f.0.str()).collect::<Vec<_>>().join(", ");
            return err_help(e.pos, format!("{n} has no field `{f}`"), format!("it has: {l}"));
        }
        let missing: Vec<&str> = decl.fields.iter().filter(|f| !vals.iter().any(|v| v.1 == f.0)).map(|f| f.0.str()).collect();
        if decl.union && vals.len() != 1 {
            return err(pos, format!("{n} is a union: set exactly one of {}", decl.fields.iter().map(|f| f.0.str()).collect::<Vec<_>>().join(", ")));
        }
        if !missing.is_empty() && !decl.union {
            return err(pos, format!("{n} is missing: {}", missing.join(", ")));
        }
        let known = match want.map(|w| self.t.k(w)) {
            Some(Tk::Struct(x, a)) if *x == d => a.clone(),
            _ => vec![],
        };
        let parts: Vec<(&Expr, &TyE)> = vals.iter().map(|(_, f, e)| (e, &decl.fields.iter().find(|x| x.0 == *f).unwrap().1)).collect();
        let (args, early) = self.infer(&decl.generics, targs, known, &parts, file, n, pos)?;
        let ty = self.t.id(Tk::Struct(d, args));
        self.not_sealed(ty, &format!("a {n} cannot be put together here"), pos)?;
        let fields = self.t.fields(ty);
        let to: Vec<(Ty, u32)> = vals.iter().map(|(_, f, _)| fields.list.iter().find(|x| x.0 == *f).map(|x| (x.1, x.2)).unwrap()).collect();
        for ((at, f, _), t) in vals.iter().zip(&to) {
            self.note(*at, *f, t.0, Some(decl.pos));
        }
        let a = dst.unwrap_or_else(|| self.slot(ty));
        if decl.union {
            let size = self.t.layout(ty).size;
            self.ins(I::Zero(a, size));
        }
        self.fill(a, &parts, &to, early)?;
        if let Some(o) = self.t.flag_at(ty) {
            self.ins(I::Store(T::I8, a.plus(o), O::C(1)));
        }
        Ok(Ex { ty, v: Val::M(a, true) })
    }
    pub(super) fn tuple(&mut self, items: &[Expr], want: Option<Ty>, dst: Option<Addr>) -> Res<Ex> {
        let known = match want.map(|w| self.t.k(w)) {
            Some(Tk::Tuple(a)) if a.len() == items.len() => Some(a.clone()),
            _ => None,
        };
        let Some(tys) = known else {
            // The layout is known only once every part has been worked out.
            let mut parts = vec![];
            for e in items {
                let ex = self.value(e, None)?;
                self.t.value_ty(ex.ty, e.pos)?;
                parts.push((ex, self.guard_val(ex)));
            }
            let ty = self.t.id(Tk::Tuple(parts.iter().map(|p| p.0.ty).collect()));
            let a = self.slot(ty);
            for ((ex, g), f) in parts.into_iter().zip(&self.t.fields(ty).list) {
                self.unguard(g);
                self.put(a.plus(f.2), f.1, ex.v);
            }
            return Ok(Ex { ty, v: Val::M(a, true) });
        };
        let ty = self.t.id(Tk::Tuple(tys));
        let a = dst.unwrap_or_else(|| self.slot(ty));
        let mut gs = vec![];
        for (e, f) in items.iter().zip(&self.t.fields(ty).list) {
            let at = a.plus(f.2);
            self.into(e, f.1, at)?;
            gs.push(self.guard(at, f.1));
        }
        gs.into_iter().for_each(|g| self.unguard(g));
        Ok(Ex { ty, v: Val::M(a, true) })
    }
    pub(super) fn qualified(&mut self, d: u32, v: Sym, args: &[Arg], want: Option<Ty>, dst: Option<Addr>, pos: Pos) -> Res<Ex> {
        let decl = self.t.enums[d as usize].0.clone();
        match decl.variants.iter().position(|x| x.0 == v) {
            Some(i) => self.variant(d, i as u32, &[], args, want, dst, pos),
            None => {
                let l = decl.variants.iter().map(|v| v.0.str()).collect::<Vec<_>>().join(", ");
                err_help(pos, format!("{} has no variant `{v}`", decl.name), format!("it has: {l}"))
            }
        }
    }
    #[allow(clippy::too_many_arguments)]
    pub(super) fn variant(&mut self, en: u32, i: u32, targs: &[TyE], args: &[Arg], want: Option<Ty>, dst: Option<Addr>, pos: Pos) -> Res<Ex> {
        let (decl, file) = self.t.enums[en as usize].clone();
        let (name, tys) = &decl.variants[i as usize];
        if tys.len() != args.len() {
            return err(pos, format!("`{name}` holds {}, found {}", plural(tys.len(), "value"), args.len()));
        }
        if let Some(a) = args.iter().find(|a| a.mutable) {
            return err(a.e.pos, "values are stored here, not borrowed; remove `mut`");
        }
        let known = match want.map(|w| self.t.k(w)) {
            Some(Tk::Enum(x, a)) if *x == en => a.clone(),
            _ => vec![],
        };
        let parts: Vec<(&Expr, &TyE)> = args.iter().map(|a| &a.e).zip(tys).collect();
        let (targs, early) = self.infer(&decl.generics, targs, known, &parts, file, *name, pos)?;
        let ty = self.t.id(Tk::Enum(en, targs));
        if self.t.scalar(ty).is_some() {
            return Ok(Ex { ty, v: Val::S(O::C(i as i64)) });
        }
        let a = dst.unwrap_or_else(|| self.slot(ty));
        let to = self.t.variants(ty).list[i as usize].1.clone();
        self.fill(a, &parts, &to, early)?;
        self.ins(I::Store(T::I32, a, O::C(i as i64)));
        Ok(Ex { ty, v: Val::M(a, true) })
    }
    /// Works out type arguments: written out, expected from context, or taken
    /// from the parts, which are then already evaluated.
    #[allow(clippy::too_many_arguments, clippy::type_complexity)]
    fn infer(&mut self, names: &[Sym], targs: &[TyE], known: Vec<Ty>, parts: &[(&Expr, &TyE)], file: u32, what: Sym, pos: Pos) -> Res<(Vec<Ty>, Vec<(Ex, Option<u32>)>)> {
        let mut got = self.type_args(names, targs)?;
        if got.is_empty() {
            got = names.iter().copied().zip(known).collect();
        }
        let mut early = vec![];
        if got.len() < names.len() {
            for (e, te) in parts {
                let want = self.param_ty(te, file, names, &got)?;
                let ex = self.value(e, want)?;
                self.t.unify(te, ex.ty, file, names, &mut got);
                early.push((ex, self.guard_val(ex)));
            }
        }
        Ok((self.finish_args(names, &got, what, pos)?, early))
    }
    /// Stores the parts of a struct or variant. Until all are in place, leaving
    /// early frees the ones already stored.
    fn fill(&mut self, a: Addr, parts: &[(&Expr, &TyE)], to: &[(Ty, u32)], early: Vec<(Ex, Option<u32>)>) -> Res<()> {
        let mut gs = vec![];
        for (i, ((e, _), (ty, o))) in parts.iter().zip(to).enumerate() {
            let at = a.plus(*o);
            if let Some((ex, g)) = early.get(i) {
                self.unguard(*g);
                let ex = self.coerce(*ex, *ty, None, e.pos)?;
                self.same(*ty, ex.ty, e.pos)?;
                self.put(at, *ty, ex.v);
            } else {
                self.into(e, *ty, at)?;
                gs.push(self.guard(at, *ty));
            }
        }
        gs.into_iter().for_each(|g| self.unguard(g));
        Ok(())
    }
    fn type_args(&mut self, names: &[Sym], targs: &[TyE]) -> Res<Bound> {
        if !targs.is_empty() && targs.len() != names.len() {
            return err(targs[0].pos, format!("expected {}, found {}", plural(names.len(), "type argument"), targs.len()));
        }
        names.iter().zip(targs).map(|(n, t)| Ok((*n, self.ty(t)?))).collect()
    }
    pub(super) fn finish_args(&self, names: &[Sym], got: &Bound, what: Sym, pos: Pos) -> Res<Vec<Ty>> {
        let find = |n: &Sym| match got.iter().find(|g| g.0 == *n) {
            Some(g) => Ok(g.1),
            None => err_help(
                pos,
                format!("cannot tell what type `{n}` of `{what}` is"),
                format!("write it out: `{what}::<...>`, or give the variable a type"),
            ),
        };
        names.iter().map(find).collect()
    }

    // ---- calls ----

    pub(super) fn call(&mut self, c: &Expr, args: &[Arg], want: Option<Ty>, dst: Option<Addr>, pos: Pos) -> Res<Ex> {
        if let ExprK::Field(b, v) = &c.k {
            // Shape.Circle(1.0)
            if let (ExprK::Name(e, _), false) = (&b.k, self.is_place(b)) {
                if let Some(Def::Enum(d)) = self.t.lookup(self.fb.file, *e, pos)? {
                    return self.qualified(d, *v, args, want, dst, pos);
                }
            }
        }
        if let Some((x, f, targs)) = self.dotted(c)? {
            // x.f(y) is f(x, y)
            let f = Expr::new(c.pos, ExprK::Name(f, targs));
            let args: Vec<Arg> = [Arg { mutable: false, e: x }].into_iter().chain(args.iter().cloned()).collect();
            return self.call(&f, &args, want, dst, pos);
        }
        let locks = self.fb.locks.len();
        if let Some((sig, to)) = self.callee(c)? {
            return self.call_value(sig, to, args, dst, locks, pos);
        }
        let (n, targs) = match &c.k {
            ExprK::Name(n, t) => (*n, &t[..]),
            ExprK::Field(_, f) => return Err(self.t.unknown("function", *f, self.fb.file, pos, &[])),
            _ => return err(pos, "this is not a function"),
        };
        if let Some(v) = self.find(n) {
            return match *self.t.k(self.fb.vars[v].ty) {
                Tk::Fn(d, _) => self.call_fn(d, targs, args, want, dst, pos),
                _ => err(pos, format!("`{n}` is a variable, not a function")),
            };
        }
        match self.t.lookup(self.fb.file, n, pos)? {
            Some(Def::Fn(d)) => self.call_fn(d, targs, args, want, dst, pos),
            Some(Def::Ext(x)) => self.call_ext(x, args, pos),
            Some(Def::Variant(e, i)) => self.variant(e, i, targs, args, want, dst, pos),
            Some(Def::Struct(_)) => err_help(pos, format!("`{n}` is a struct"), format!("write `{n} {{ field: value }}`")),
            Some(_) => err(pos, format!("`{n}` cannot be called")),
            None => self.builtin(n, targs, args, want, dst, pos),
        }
    }
    /// Takes `x.f` apart if it names a function `f` for `x`, and not a function
    /// kept in a field of `x`.
    fn dotted(&mut self, c: &Expr) -> Res<Option<(Expr, Sym, Vec<TyE>)>> {
        let (x, f, targs) = match &c.k {
            ExprK::Dot(x, f, t) => (x, *f, t.clone()),
            ExprK::Field(x, f) => {
                if self.peek(c).is_some_and(|t| matches!(self.t.k(t), Tk::Sig(..))) {
                    return Ok(None);
                }
                (x, *f, vec![])
            }
            _ => return Ok(None),
        };
        let def = self.t.lookup(self.fb.file, f, c.pos)?;
        if self.find(f).is_none() {
            let changes = match def {
                Some(Def::Fn(d)) => self.t.fns[d as usize].0.params.first().is_some_and(|p| p.mode == Mode::Mut),
                _ => f.str() == "replace",
            };
            if changes {
                return err_help(c.pos, format!("`{f}` changes this value"), format!("write `{f}(mut ..., ...)`, so that the call shows it"));
            }
            if def.is_none() && !BUILTINS.contains(&f.str()) {
                return Ok(None);
            }
        }
        Ok(Some(((**x).clone(), f, targs)))
    }
    fn call_fn(&mut self, d: u32, targs: &[TyE], args: &[Arg], want: Option<Ty>, dst: Option<Addr>, pos: Pos) -> Res<Ex> {
        let spent = self.fb.spent.take();
        let (decl, file) = self.t.fns[d as usize].clone();
        let names = &decl.generics;
        self.arity(decl.name, args, decl.params.len(), pos)?;
        // In a function of an interface, `self` tells the first type parameter.
        let me = self.t.iface_of.get(&d).copied().filter(|_| matches!(decl.params.first().map(|p| &p.ty.k), Some(TyK::Name(n, _)) if n.str() == "Self"));
        let own = if me.is_some() && targs.len() + 1 == names.len() { &names[1..] } else { names };
        let mut got = self.type_args(own, targs)?;
        // Borrowed variables are resolved last, once every other argument is
        // done, so nothing evaluated in between can invalidate them.
        let mut late: Vec<Option<Ty>> = vec![None; args.len()];
        for (i, (a, p)) in args.iter().zip(&decl.params).enumerate() {
            self.arg_mode(a, p.mode, &format!("`{}`", decl.name))?;
            let borrow = self.is_view(&a.e) || self.is_place(&a.e) || self.is_const(&a.e);
            let mut t = if borrow { self.peek(&a.e) } else { None };
            if let Some(Tk::Boxed(_)) = t.map(|t| self.t.k(t)) {
                t = Some(match (me, i) {
                    (Some(iface), 0) => self.boxed_self(iface, t.unwrap()),
                    _ => self.boxed_arg(&p.ty, t.unwrap(), file, names, &got)?,
                });
            }
            if let Some(&Tk::Code(..)) = t.map(|t| self.t.k(t)) {
                continue;
            }
            if let Some(t) = t {
                self.t.unify(&p.ty, t, file, names, &mut got);
                if p.mode == Mode::Mut || (p.mode == Mode::Read && self.t.scalar(t).is_none()) {
                    late[i] = Some(t);
                }
            } else if a.mutable {
                // Reports what is wrong with it.
                self.place(&a.e, true)?;
            }
        }
        if let (Some(w), true) = (want, got.len() < names.len()) {
            self.t.unify(&decl.ret, w, file, names, &mut got);
        }
        let mut ptys = vec![UNIT; args.len()];
        let mut vals: Vec<Option<O>> = vec![None; args.len()];
        let mut guards = vec![];
        let locks = self.fb.locks.len();
        // Functions come after everything else, which helps to tell their types.
        let is_code = |a: &Arg, p: &Param| matches!(a.e.k, ExprK::Closure(_)) || (p.mode == Mode::Read && matches!(p.ty.k, TyK::Fn(..)));
        let mut lent: Vec<(usize, func::Clo)> = vec![];
        // Their positions have their turn like everything else, though.
        let busy = args.iter().any(|a| !plain(&a.e));
        let pairs = || args.iter().zip(&decl.params).enumerate().filter(|(i, _)| busy || late[*i].is_none());
        for (i, (a, p)) in pairs().filter(|(_, (a, p))| !is_code(a, p)).chain(pairs().filter(|(_, (a, p))| is_code(a, p))) {
            if late[i].is_some() {
                self.positions(&a.e, true)?;
                continue;
            }
            if let (TyK::Fn(.., par), Mode::Read) = (&p.ty.k, p.mode) {
                match &a.e.k {
                    ExprK::Closure(c) => {
                        let hint = self.open_hint(&p.ty, file, names, &got)?;
                        let clo = self.closure(c, &hint, true, a.e.pos)?;
                        self.t.unify(&p.ty, clo.sig, file, names, &mut got);
                        lent.push((i, clo));
                        continue;
                    }
                    ExprK::Name(n, _) => {
                        if let Some((ty, o)) = self.fn_arg(*n, a.e.pos, &p.ty, file, names, &mut got)? {
                            if *par {
                                self.check_par(ty, *n, a.e.pos)?;
                            }
                            (ptys[i], vals[i]) = (ty, o);
                            continue;
                        }
                    }
                    _ => {}
                }
            }
            let ex = if let ExprK::Closure(c) = &a.e.k {
                let hint = match (&p.ty.k, self.param_ty(&p.ty, file, names, &got)?) {
                    (TyK::Fn(..), _) => self.open_hint(&p.ty, file, names, &got)?,
                    (_, t) => self.hint(t),
                };
                self.closure_value(c, &hint, None, a.e.pos)?
            } else if p.mode == Mode::Move && matches!(a.e.k, ExprK::Name(n, _) if spent == Some(n)) {
                self.eval(&a.e, None, None)?
            } else {
                let pt = self.param_ty(&p.ty, file, names, &got)?;
                self.fb.brief = p.mode == Mode::Read && matches!(a.e.k, ExprK::List(_));
                self.value(&a.e, pt)?
            };
            if ex.ty == NEVER {
                return Ok(ex);
            }
            let ex = match me {
                Some(iface) if i == 0 && self.boxed_self(iface, ex.ty) != ex.ty => self.unbox(ex, None),
                _ => ex,
            };
            self.t.unify(&p.ty, ex.ty, file, names, &mut got);
            let ex = match self.param_ty(&p.ty, file, names, &got)? {
                Some(w) => self.coerce(ex, w, None, a.e.pos)?,
                None => ex,
            };
            ptys[i] = ex.ty;
            let g = self.guard_val(ex);
            if p.mode == Mode::Move {
                guards.push(g);
            }
            vals[i] = Some(match ex.v {
                Val::S(o) => o,
                Val::M(at, _) => self.lea(at),
                Val::None => return err(a.e.pos, "this has no value"),
            });
        }
        let mut back = vec![];
        for (i, (a, p)) in args.iter().zip(&decl.params).enumerate() {
            let Some(seen) = late[i] else { continue };
            let want = self.param_ty(&p.ty, file, names, &got)?;
            let (ty, o) = self.lend_to(&a.e, p.mode == Mode::Mut, seen, want, &mut back)?;
            (ptys[i], vals[i]) = (ty, Some(o));
        }
        for (i, clo) in lent {
            let par = matches!(decl.params[i].ty.k, TyK::Fn(.., true));
            let (ty, o) = self.lend_closure(&clo, par, &mut back, args[i].e.pos)?;
            (ptys[i], vals[i]) = (ty, Some(o));
        }
        let targs = self.finish_args(names, &got, decl.name, pos)?;
        self.check_bounds(d, &targs, pos)?;
        for (i, (a, p)) in args.iter().zip(&decl.params).enumerate() {
            let have = match *self.t.k(ptys[i]) {
                Tk::Fn(..) => continue,
                Tk::Code(_, sig) => sig,
                _ => ptys[i],
            };
            let want = self.param_ty(&p.ty, file, names, &got)?.unwrap();
            // A `soa` list is welcome wherever an ordinary one is.
            let split = matches!((self.t.k(want), self.t.k(ptys[i])), (Tk::List(a), Tk::Soa(b)) if a == b);
            if !split {
                self.same(want, have, a.e.pos)?;
            }
        }
        let id = self.instance(d, targs, ptys)?;
        let ret = self.sigs[id as usize].ret;
        let r = self.t.scalar(ret).map(|t| self.v(t));
        let mut ops = vec![];
        let mut v = r.map_or(Val::None, |r| Val::S(O::V(r)));
        if r.is_none() && ret != UNIT && ret != NEVER {
            let a = dst.unwrap_or_else(|| self.slot(ret));
            ops.push(self.lea(a));
            v = Val::M(a, true);
        }
        ops.extend(vals.into_iter().flatten());
        guards.into_iter().for_each(|g| self.unguard(g));
        self.ins(I::Call(r, id, ops));
        self.after_call(ret, locks, back);
        Ok(Ex { ty: ret, v })
    }
    /// For `x = f(x, ...)`: `x`, if `f` can be given the variable itself instead of a copy.
    pub(super) fn spent_by(&mut self, to: &Expr, from: &Expr) -> Option<Sym> {
        /// Whether `e` cannot leave early, and does not look at `x`.
        fn apart(e: &Expr, x: Sym) -> bool {
            match &e.k {
                ExprK::Unit | ExprK::Int(_) | ExprK::Char(_) | ExprK::Float(_) | ExprK::Bool(_) | ExprK::Str(_) => true,
                ExprK::Name(n, _) => *n != x,
                ExprK::Field(a, _) | ExprK::Un(_, a) | ExprK::Cast(a, _) => apart(a, x),
                ExprK::Index(a, b) | ExprK::Bin(_, a, b) => apart(a, x) && apart(b, x),
                ExprK::Call(f, args) => apart(f, x) && args.iter().all(|a| apart(&a.e, x)),
                _ => false,
            }
        }
        let (ExprK::Name(x, _), ExprK::Call(f, args)) = (&to.k, &from.k) else { return None };
        let v = self.find(*x)?;
        let (loc, ty, cap) = (self.fb.vars[v].loc, self.fb.vars[v].ty, self.fb.vars[v].cap);
        // Others may see a variable of the caller, should the call never come back.
        let own = matches!(loc, Loc::M(Addr { base: Base::Slot(_), .. })) && cap.is_none();
        let itself = |a: &&Arg| matches!(a.e.k, ExprK::Name(n, _) if n == *x);
        let fits = own && self.t.layout(ty).copy && self.t.scalar(ty).is_none();
        (fits && apart(f, *x) && args.iter().filter(itself).count() == 1 && args.iter().all(|a| itself(&a) || apart(&a.e, *x))).then_some(*x)
    }
    fn is_const(&self, e: &Expr) -> bool {
        matches!(&e.k, ExprK::Name(n, _) if self.find(*n).is_none() && matches!(self.t.lookup(self.fb.file, *n, e.pos), Ok(Some(Def::Const(_)))))
    }
    /// What an interface's function sees when called on a box: what is inside,
    /// unless boxes have the interface themselves.
    fn boxed_self(&mut self, iface: u32, mut t: Ty) -> Ty {
        while let Tk::Boxed(inner) = *self.t.k(t) {
            if self.has(iface, t).is_ok() {
                break;
            }
            t = inner;
        }
        t
    }
    /// What a parameter declared as `p` sees when it is given a box.
    fn boxed_arg(&mut self, p: &TyE, t: Ty, file: u32, names: &[Sym], got: &Bound) -> Res<Ty> {
        if let Some(w) = self.param_ty(p, file, names, got)? {
            return Ok(self.seen_as(w, t));
        }
        Ok(match &p.k {
            TyK::Boxed(_) => t,
            TyK::Name(n, _) if names.contains(n) => t,
            _ => self.unboxed(t),
        })
    }
    /// The place's address. Values living in a register or a `soa` list get a
    /// temporary, noted in `back` when changes must be stored back.
    pub(super) fn addressable(&mut self, pl: Place, write: bool, back: &mut Vec<(Place, Addr)>) -> Addr {
        if let Loc::M(at) = pl.loc {
            return at;
        }
        let ex = self.read(&pl);
        let at = self.slot(pl.ty);
        self.put(at, pl.ty, ex.v);
        if write {
            back.push((pl, at));
        }
        at
    }
    pub(super) fn after_call(&mut self, ret: Ty, locks: usize, back: Vec<(Place, Addr)>) {
        self.fb.locks.truncate(locks);
        for (pl, at) in back {
            let v = self.load_ty(pl.ty, at);
            self.write(&pl, v);
        }
        if ret == NEVER {
            self.dead();
        }
    }
    /// The parameter's type, if every type parameter in it is known by now.
    pub(super) fn param_ty(&mut self, t: &TyE, file: u32, names: &[Sym], got: &Bound) -> Res<Option<Ty>> {
        fn known(t: &TyE, names: &[Sym], got: &Bound) -> bool {
            match &t.k {
                TyK::Name(n, a) => (!names.contains(n) || got.iter().any(|g| g.0 == *n)) && a.iter().all(|a| known(a, names, got)),
                TyK::List(a) | TyK::Soa(a) | TyK::Array(a, _) | TyK::Boxed(a) => known(a, names, got),
                TyK::Tuple(a) => a.iter().all(|a| known(a, names, got)),
                TyK::Fn(a, r, _) => a.iter().all(|a| known(&a.1, names, got)) && known(r, names, got),
                TyK::Unit | TyK::Any(_) => true,
            }
        }
        if !known(t, names, got) {
            return Ok(None);
        }
        self.t.resolve(t, &Env { file, gen: Rc::new(got.clone()) }).map(Some)
    }
    /// A function passed by name. Each one gets its own version of the callee,
    /// so calls through it are direct and can be inlined. None if the name is
    /// a variable holding a function, which is borrowed like other values.
    fn fn_arg(&mut self, n: Sym, pos: Pos, te: &TyE, file: u32, names: &[Sym], got: &mut Bound) -> Res<Option<(Ty, Option<O>)>> {
        if let Some(v) = self.find(n) {
            let (ty, loc) = (self.fb.vars[v].ty, self.fb.vars[v].loc);
            match (self.t.k(ty), loc) {
                (&Tk::Code(_, sig), Loc::V(env)) => {
                    self.t.unify(te, sig, file, names, got);
                    return Ok(Some((ty, Some(O::V(env)))));
                }
                (Tk::Fn(..), _) => {}
                _ => return Ok(None),
            }
        }
        let ex = self.name(n, &[], None, None, pos)?;
        let Tk::Fn(d, _) = *self.t.k(ex.ty) else { return err(pos, format!("`{n}` is not a function")) };
        let TyK::Fn(pa, pr, _) = &te.k else { unreachable!() };
        let (decl, dfile) = self.t.fns[d as usize].clone();
        if decl.params.len() != pa.len() {
            return err(pos, format!("`{n}` must take {}, not {}", plural(pa.len(), "parameter"), decl.params.len()));
        }
        if let Some((p, _)) = decl.params.iter().zip(pa).find(|(p, a)| p.mode != a.0) {
            return err(pos, format!("`{n}` must take `{}` as {}", p.name, match pa[decl.params.iter().position(|x| x.name == p.name).unwrap()].0 {
                Mode::Read => "a plain parameter, without `mut` or `move`",
                Mode::Mut => "a `mut` parameter",
                Mode::Move => "a `move` parameter",
            }));
        }
        if decl.generics.is_empty() {
            let env = Env { file: dfile, gen: Rc::default() };
            let pairs = decl.params.iter().map(|p| &p.ty).zip(pa.iter().map(|a| &a.1)).chain([(&decl.ret, &**pr)]);
            for (have, need) in pairs {
                let t = self.t.resolve(have, &env)?;
                self.t.unify(need, t, file, names, got);
                if let Some(w) = self.param_ty(need, file, names, got)? {
                    self.same(w, t, pos)?;
                }
            }
        }
        Ok(Some((ex.ty, None)))
    }
    /// C functions: numbers by value, strings as zero-terminated text, lists as
    /// a pointer to their items, structs and arrays as a pointer.
    fn call_ext(&mut self, x: u32, args: &[Arg], pos: Pos) -> Res<Ex> {
        let d = self.t.exts[x as usize].d.clone();
        let env = Env { file: self.t.exts[x as usize].file, gen: Rc::default() };
        if !d.open || args.len() < d.params.len() {
            self.arity(d.name, args, d.params.len(), pos)?;
        }
        let ret = self.t.resolve(&d.ret, &env)?;
        let rt = self.t.scalar(ret);
        let mut c = raw::CArgs::default();
        let mut out = None;
        if rt.is_none() && ret != UNIT && ret != NEVER {
            out = Some(self.c_result(ret, &mut c, d.ret.pos)?);
        }
        let mut back = vec![];
        let locks = self.fb.locks.len();
        for (a, p) in args.iter().zip(&d.params) {
            let ty = self.t.resolve(&p.ty, &env)?;
            if p.mode == Mode::Move && self.t.scalar(ty).is_none() {
                let ex = self.eval(&a.e, Some(ty), None)?;
                self.same(ty, ex.ty, a.e.pos)?;
                let at = self.hold(ex);
                self.by_value(ty, at, &mut c, p.ty.pos)?;
                continue;
            }
            let write = p.mode == Mode::Mut;
            if let Tk::Sig(..) = self.t.k(ty) {
                let o = if a.e.k.is_null() {
                    O::C(0)
                } else {
                    let (have, o) = self.callback(&a.e, Some(ty))?;
                    self.same(ty, have, a.e.pos)?;
                    o
                };
                c.push(T::I64, o);
                continue;
            }
            if a.mutable != write {
                return err(a.e.pos, if write { "this argument needs `mut`" } else { "this argument is not `mut`" });
            }
            let mut at = if write {
                let pl = self.place(&a.e, true)?;
                self.lock(pl.root.clone(), true);
                self.same(ty, pl.ty, a.e.pos)?;
                self.addressable(pl, true, &mut back)
            } else {
                let ex = self.eval(&a.e, Some(ty), None)?;
                self.same(ty, ex.ty, a.e.pos)?;
                if let Val::S(o) = ex.v {
                    let o = self.snap(o);
                    c.number(self.t.k(ty), self.t.scalar(ty).unwrap(), o);
                    continue;
                }
                let root = self.root(&a.e);
                self.lock(root, false);
                self.hold(ex)
            };
            if ty == STR && !write {
                let z = self.slot(STR);
                let f = self.std_fn("__c_str");
                let (x, y) = (self.lea(z), self.lea(at));
                self.ins(I::Call(None, f, vec![x, y]));
                self.guard(z, STR);
                at = z;
            }
            let list = matches!(self.t.k(ty), Tk::Str | Tk::List(_));
            let o = if list { self.load(T::I64, at) } else { self.lea(at) };
            c.push(T::I64, o);
        }
        let lib = self.t.exts[x as usize].lib.clone();
        // Files in std/os put this before names that the library has too.
        let name = d.name.str().strip_prefix("__c_").unwrap_or(d.name.str());
        let open = d.open.then_some(c.how.len());
        for a in &args[d.params.len()..] {
            self.open_arg(a, &mut c)?;
        }
        let id = self.ext_fn(ExtFn { name: name.into(), lib, params: c.how, ret: rt, parts: c.parts, fills: c.fills, open });
        let r = rt.map(|t| self.v(t));
        self.ins(I::Ext(r, id, c.ops));
        self.after_call(ret, locks, back);
        if let Some((from, a)) = out {
            let n = self.t.layout(ret).size;
            if from != a {
                self.ins(I::Copy(a, from, n));
            }
            return Ok(Ex { ty: ret, v: Val::M(a, true) });
        }
        Ok(Ex { ty: ret, v: r.map_or(Val::None, |r| Val::S(O::V(r))) })
    }
    /// Asks the system for something, by the number Linux on x86-64 has for it.
    pub(super) fn system(&mut self, mut v: Vec<O>) -> O {
        if self.m.os != Os::Linux {
            v.resize(7, O::C(0));
            return self.std_call("__system", &v);
        }
        let d = self.v(T::I64);
        self.ins(I::Sys(d, v));
        O::V(d)
    }
    fn ext(&mut self, name: &str, params: Vec<T>, ret: Option<T>) -> u32 {
        let params = params.into_iter().map(Pass::T).collect();
        self.ext_fn(ExtFn { name: name.into(), lib: String::new(), params, ret, parts: vec![], fills: 0, open: None })
    }
    fn ext_fn(&mut self, e: ExtFn) -> u32 {
        if let Some(i) = self.m.exts.iter().position(|x| *x == e) {
            return i as u32;
        }
        self.m.exts.push(e);
        self.m.exts.len() as u32 - 1
    }
    pub(super) fn arity(&self, n: Sym, args: &[Arg], want: usize, pos: Pos) -> Res<()> {
        if args.len() != want {
            return err(pos, format!("`{n}` takes {}, found {}", plural(want, "argument"), args.len()));
        }
        Ok(())
    }

    // ---- built-in functions ----

    fn builtin(&mut self, n: Sym, targs: &[TyE], args: &[Arg], want: Option<Ty>, dst: Option<Addr>, pos: Pos) -> Res<Ex> {
        let name = n.str();
        if name.starts_with("__") && self.is_std[self.fb.file as usize] {
            return self.intrinsic(name, targs, args, want, dst, pos);
        }
        match name {
            "len" => {
                self.arity(n, args, 1, pos)?;
                let e = &args[0].e;
                let p = if let ExprK::Slice(..) = e.k {
                    let ex = self.eval(e, None, None)?;
                    Place { ty: ex.ty, loc: Loc::M(self.hold(ex)), root: None }
                } else {
                    let p = self.place(e, false)?;
                    self.open_place(p)
                };
                let o = match (self.t.k(p.ty).clone(), p.loc) {
                    (Tk::Array(_, n) | Tk::Lanes(_, n), _) => O::C(n as i64),
                    (Tk::Str | Tk::List(_) | Tk::Soa(_), Loc::M(a)) => self.load(T::I64, a.plus(8)),
                    _ => return err(pos, format!("{} has no length", self.t.name(p.ty))),
                };
                Ok(Ex { ty: I64, v: Val::S(o) })
            }
            "address" => {
                self.arity(n, args, 1, pos)?;
                let e = &args[0].e;
                let code = match &e.k {
                    ExprK::Closure(_) => true,
                    ExprK::Name(f, _) => !self.is_place(e) && matches!(self.t.lookup(self.fb.file, *f, pos)?, Some(Def::Fn(_))),
                    _ => false,
                };
                if code {
                    let (_, o) = self.callback(e, None)?;
                    return Ok(Ex { ty: PTR, v: Val::S(o) });
                }
                let p = self.place(&args[0].e, false)?;
                let p = self.open_place(p);
                let o = match (self.t.k(p.ty).clone(), p.loc) {
                    (Tk::Soa(_), _) => return err(pos, "the items of a `soa` list have no single address"),
                    (Tk::Str | Tk::List(_), Loc::M(a)) => self.load(T::I64, a),
                    (_, Loc::M(a)) => self.lea(a),
                    _ => return err_help(pos, "a single number has no address", "put it in a struct or an array"),
                };
                Ok(Ex { ty: PTR, v: Val::S(o) })
            }
            "copy" => {
                self.arity(n, args, 1, pos)?;
                let ex = self.eval(&args[0].e, want, None)?;
                if let Tk::Fn(..) | Tk::Code(..) = self.t.k(ex.ty) {
                    return self.fn_value(ex, want, dst, pos);
                }
                let whole = |t: &Types, x: Ty| matches!(t.k(x), Tk::Struct(d, _) if t.structs[*d as usize].0.drop.is_some() && t.structs[*d as usize].0.copy.is_none());
                if let Some(t) = self.t.inside(ex.ty, &whole) {
                    let (name, all) = (self.t.name(t), self.t.name(ex.ty));
                    let inner = if t == ex.ty { String::new() } else { format!(", because it holds {name}") };
                    return err_help(pos, format!("{all} cannot be copied{inner}"), format!("{name} has a clean-up function, so there is only one of each; hand it over instead"));
                }
                match ex.v {
                    Val::S(o) => Ok(Ex { ty: ex.ty, v: Val::S(self.snap(o)) }),
                    Val::M(..) => {
                        let a = self.hold(ex);
                        let out = dst.unwrap_or_else(|| self.slot(ex.ty));
                        self.copy_at(out, a, ex.ty);
                        Ok(Ex { ty: ex.ty, v: Val::M(out, true) })
                    }
                    Val::None => err(pos, "this has no value to copy"),
                }
            }
            "replace" => {
                self.arity(n, args, 2, pos)?;
                if !args[0].mutable {
                    return err_help(args[0].e.pos, "`replace` changes this argument", "write `mut` before it to allow that");
                }
                let ty = self.peek(&args[0].e);
                let new = self.value(&args[1].e, ty)?;
                let g = self.guard_val(new);
                let p = self.place(&args[0].e, true)?;
                self.unguard(g);
                let old = match self.read(&p).v {
                    Val::S(o) => {
                        let d = self.v(self.t.scalar(p.ty).unwrap());
                        self.ins(I::Mov(d, o));
                        Val::S(O::V(d))
                    }
                    v => {
                        let out = self.slot(p.ty);
                        self.put(out, p.ty, v);
                        Val::M(out, true)
                    }
                };
                self.write(&p, new.v);
                Ok(Ex { ty: p.ty, v: old })
            }
            "print" | "write" | "eprint" => {
                let f = if name == "eprint" { "__eprint" } else { "__print" };
                let nl = O::C((name != "write") as i64);
                if args.is_empty() {
                    self.std_call(f, &[O::C(0), O::C(0), nl]);
                    return Ok(NOTHING);
                }
                self.arity(n, args, 1, pos)?;
                let ex = self.eval(&args[0].e, None, None)?;
                let ex = self.open(ex);
                if let (Tk::Int(bits, signed), Val::S(x), "__print") = (self.t.k(ex.ty).clone(), ex.v, f) {
                    if signed || bits < 64 {
                        let x = self.cast(ex.ty, I64, x, pos)?;
                        self.std_call("__print_int", &[x, nl]);
                        return Ok(NOTHING);
                    }
                }
                let a = if ex.ty == STR {
                    self.hold(ex)
                } else {
                    self.guard_val(ex);
                    let s = self.slot(STR);
                    self.ins(I::Zero(s, 24));
                    self.guard(s, STR);
                    self.fmt(s, ex, false, args[0].e.pos)?;
                    s
                };
                let (p, l) = (self.load(T::I64, a), self.load(T::I64, a.plus(8)));
                self.std_call(f, &[p, l, nl]);
                Ok(NOTHING)
            }
            "panic" => {
                self.arity(n, args, 1, pos)?;
                let ex = self.eval(&args[0].e, None, None)?;
                self.same(STR, ex.ty, args[0].e.pos)?;
                let a = self.hold(ex);
                let (p, l) = (self.load(T::I64, a), self.load(T::I64, a.plus(8)));
                let [x, y] = self.loc_args(pos);
                self.std_call("__panic", &[x, y, p, l, O::C(0)]);
                Ok(Ex { ty: NEVER, v: Val::None })
            }
            "assert" => {
                self.arity(n, args, 1, pos)?;
                let (ok, bad) = (self.block(), self.block());
                self.cond(&args[0].e, ok, bad)?;
                self.switch(bad);
                self.fb.f.blocks[bad as usize].cold = true;
                self.panic(pos, "assertion failed");
                self.switch(ok);
                Ok(NOTHING)
            }
            "unwrap" => {
                self.arity(n, args, 1, pos)?;
                let ex = self.value(&args[0].e, None)?;
                let ex = self.unbox(ex, None);
                let (Val::M(a, _), "Option" | "Result") = (ex.v, self.outcome(ex.ty)) else {
                    return err(pos, format!("`unwrap` needs an Option or a Result, found {}", self.t.name(ex.ty)));
                };
                let vars = self.t.variants(ex.ty);
                let tag = self.load(T::I32, a);
                let bad = self.cmp(Cc::Ne, T::I32, tag, O::C(0));
                self.cold_if(bad, |s| {
                    let msg = s.slot(STR);
                    s.ins(I::Zero(msg, 24));
                    s.push_lit(msg, format!("unwrap failed: the value was {}", vars.list[1].0).as_bytes());
                    if let Some((t, o)) = vars.list[1].1.first() {
                        s.push_lit(msg, b": ");
                        let v = s.load_ty(*t, a.plus(*o));
                        s.fmt(msg, Ex { ty: *t, v }, false, pos)?;
                    }
                    let (p, l) = (s.load(T::I64, msg), s.load(T::I64, msg.plus(8)));
                    let [x, y] = s.loc_args(pos);
                    s.std_call("__panic", &[x, y, p, l, O::C(0)]);
                    Ok(())
                })?;
                Ok(self.payload(ex.ty, a))
            }
            _ => {
                if let Some(r) = self.lanes_call(name, args, pos)? {
                    return Ok(r);
                }
                if let Some(r) = self.raw_call(n, targs, args, pos)? {
                    return Ok(r);
                }
                {
                    let own = ["address", "assert", "copy", "eprint", "len", "panic", "print", "replace", "unwrap", "write"];
                    Err(self.t.unknown("function", n, self.fb.file, pos, &own.map(sym)))
                }
            }
        }
    }

    /// Raw operations only the built-in library may use.
    fn intrinsic(&mut self, name: &str, targs: &[TyE], args: &[Arg], want: Option<Ty>, dst: Option<Addr>, pos: Pos) -> Res<Ex> {
        let int = |o| Ok(Ex { ty: I64, v: Val::S(o) });
        let e = |i: usize| &args[i].e;
        // All arguments from position `n` on, as 64-bit integers.
        let nums = |s: &mut Self, n: usize| args[n..].iter().map(|a| s.index(&a.e)).collect::<Res<Vec<O>>>();
        let list = |s: &mut Self| -> Res<(Ty, Addr)> {
            let p = s.place(&args[0].e, false)?;
            match p.loc {
                Loc::M(a) => Ok((p.ty, a)),
                _ => err(pos, "expected a list"),
            }
        };
        match name {
            "__ptr" | "__cap" => {
                let (_, a) = list(self)?;
                int(self.load(T::I64, a.plus(if name == "__cap" { 16 } else { 0 })))
            }
            // __set(xs, ptr, len, cap)
            "__set" => {
                let v = nums(self, 1)?;
                let (_, a) = list(self)?;
                for (i, o) in v.into_iter().enumerate() {
                    self.ins(I::Store(T::I64, a.plus(i as u32 * 8), o));
                }
                Ok(NOTHING)
            }
            "__set_len" => {
                let n = self.index(e(1))?;
                let (_, a) = list(self)?;
                self.ins(I::Store(T::I64, a.plus(8), n));
                Ok(NOTHING)
            }
            "__size" => {
                let (t, _) = list(self)?;
                int(O::C(self.item_size(t) as i64))
            }
            "__is_soa" => {
                let (t, _) = list(self)?;
                Ok(Ex { ty: BOOL, v: Val::S(O::C(matches!(self.t.k(t), Tk::Soa(_)) as i64)) })
            }
            // __shift(xs, from_ptr, from_cap, from, to_ptr, to_cap, to, n): move
            // items between two blocks laid out for this list, fields and all.
            "__shift" => {
                let v = nums(self, 1)?;
                let (t, _) = list(self)?;
                let sizes = match *self.t.k(t) {
                    Tk::Soa(s) => self.soa_sizes(s),
                    _ => vec![self.item_size(t)],
                };
                let mut before = 0i64;
                for size in sizes {
                    let at = |s: &mut Self, p: O, cap: O, i: O| {
                        let skip = s.bin(Op::Mul, T::I64, cap, O::C(before));
                        let p = if before == 0 { p } else { s.bin(Op::Add, T::I64, p, skip) };
                        let off = s.bin(Op::Mul, T::I64, i, O::C(size as i64));
                        s.bin(Op::Add, T::I64, p, off)
                    };
                    let from = at(self, v[0], v[1], v[2]);
                    let to = at(self, v[3], v[4], v[5]);
                    let n = self.bin(Op::Mul, T::I64, v[6], O::C(size as i64));
                    self.ins(I::MemMove(to, from, n));
                    before += size as i64;
                }
                Ok(NOTHING)
            }
            // __init(mut xs, i, value): store without freeing what was there.
            "__init" => {
                let i = self.index(e(1))?;
                let et = self.peek(e(0)).and_then(|t| self.elem(t));
                let v = self.value(e(2), et)?;
                let p = self.place(e(0), true)?;
                let at = self.item(p, i, None)?;
                self.write(&at, v.v);
                Ok(NOTHING)
            }
            // __take(mut xs, i): read an item out; the list must then forget it.
            "__take" => {
                let i = self.index(e(1))?;
                let p = self.place(e(0), true)?;
                let at = self.item(p, i, None)?;
                let v = match self.read(&at).v {
                    Val::M(a, _) => {
                        let out = dst.unwrap_or_else(|| self.slot(at.ty));
                        self.put(out, at.ty, Val::M(a, false));
                        Val::M(out, true)
                    }
                    v => v,
                };
                Ok(Ex { ty: at.ty, v })
            }
            "__deref" => {
                let whole = Expr::new(pos, ExprK::Call(Box::new(Expr::new(pos, ExprK::Name(sym(name), targs.to_vec()))), args.to_vec()));
                let p = self.place(&whole, false)?;
                Ok(self.read(&p))
            }
            // __at(xs, i): an item without a range check.
            "__at" => {
                let i = self.index(e(1))?;
                let p = self.place(e(0), false)?;
                let at = self.item(p, i, None)?;
                Ok(self.read(&at))
            }
            // __drop_items(mut xs, from, to)
            "__drop_items" => {
                let v = nums(self, 1)?;
                let (ty, a) = list(self)?;
                let et = self.elem(ty).unwrap();
                if !self.t.layout(et).copy {
                    let n = self.bin(Op::Sub, T::I64, v[1], v[0]);
                    self.counted(n, |s, i| {
                        let i = s.bin(Op::Add, T::I64, O::V(i), v[0]);
                        if let Loc::M(at) = s.item(Place { ty, loc: Loc::M(a), root: None }, i, None)?.loc {
                            s.drop_at(at, et);
                        }
                        Ok(())
                    })?;
                }
                Ok(NOTHING)
            }
            // __load::<T>(p), __load::<T>(p, i): the T at an address, or the i-th from there.
            // LLVM knows that two of them differ, which it does not know of sums. The same
            // goes for __deref::<T>(p, i) and __store(p, x, i).
            "__load" => {
                let ty = self.ty(&targs[0])?;
                let at = self.nth(e(0), args.get(1).map(|a| &a.e), ty)?;
                Ok(Ex { ty, v: self.load_ty(ty, at) })
            }
            "__store" => {
                let p = self.index(e(0))?;
                let mut at = Addr::v(self.reg(T::I64, p));
                let i = args.get(2).map(|i| self.index(&i.e)).transpose()?;
                let (ty, o) = self.scalar(e(1), None)?;
                if let Some(i) = i {
                    let size = self.t.layout(ty).size;
                    at = self.offset(at, i, size);
                }
                self.put(at, ty, Val::S(o));
                Ok(NOTHING)
            }
            // Reads the memory at an address into the cache while other work goes on. It may be
            // any address.
            "__prefetch" => {
                let p = self.index(e(0))?;
                let at = Addr::v(self.reg(T::I64, p));
                self.ins(I::Fetch(at));
                Ok(NOTHING)
            }
            "__memcpy" | "__memmove" | "__memset" => {
                let v = nums(self, 0)?;
                self.ins(match name {
                    "__memcpy" => I::MemCpy(v[0], v[1], v[2]),
                    "__memmove" => I::MemMove(v[0], v[1], v[2]),
                    _ => I::MemSet(v[0], v[1], v[2]),
                });
                Ok(NOTHING)
            }
            "__syscall" => {
                let v = nums(self, 0)?;
                int(self.system(v))
            }
            // The real thing, for the files in std/os.
            "__svc" => {
                let v = nums(self, 0)?;
                let d = self.v(T::I64);
                self.ins(I::Sys(d, v));
                int(O::V(d))
            }
            "__os" => int(O::C(self.m.os as i64)),
            "__keep" => {
                let ex = self.eval(e(0), None, None)?;
                let (a, d) = (self.hold(ex), self.v(T::I8));
                self.ins(I::Peek(d, a));
                Ok(NOTHING)
            }
            "__set_tls" => {
                let p = self.index(e(0))?;
                if self.m.kind == Kind::Library || self.m.os != Os::Linux {
                    self.ins(I::SetTls(p));
                } else {
                    let d = self.v(T::I64);
                    self.ins(I::Sys(d, vec![O::C(158), O::C(4097), p]));
                }
                Ok(NOTHING)
            }
            "__text" => Ok(Ex { ty: BOOL, v: Val::S(O::C((self.ty(&targs[0])? == STR) as i64)) }),
            // Whether the system can start threads, even if this program does not ask for any.
            "__crews" => Ok(Ex { ty: BOOL, v: Val::S(O::C((self.m.kind != Kind::Bare && self.m.os != Os::Wasm) as i64)) }),
            "__bare" => Ok(Ex { ty: BOOL, v: Val::S(O::C((self.m.kind == Kind::Bare) as i64)) }),
            "__frame" | "__calls" => {
                let d = self.v(T::I64);
                self.ins(if name == "__frame" { I::Frame(d) } else { I::Calls(d) });
                int(O::V(d))
            }
            // Whether this is a release build, for code that is large and only pays off there.
            "__optimized" => Ok(Ex { ty: BOOL, v: Val::S(O::C(self.m.optimized as i64)) }),
            "__threads" => Ok(Ex { ty: BOOL, v: Val::S(O::C(self.m.threads as i64)) }),
            "__has_c" => Ok(Ex { ty: BOOL, v: Val::S(O::C(!self.m.libs.is_empty() as i64)) }),
            "__tls" => {
                let d = self.v(T::I64);
                self.ins(if self.m.threads { I::Tls(d) } else { I::Rt(d) });
                int(O::V(d))
            }
            // __atomic_cas(at, old, new) and so on; all give the value from before.
            "__atomic_load" | "__atomic_add" | "__atomic_swap" | "__atomic_cas" => {
                let v = nums(self, 0)?;
                let (p, d) = (self.reg(T::I64, v[0]), self.v(T::I64));
                let op = match name {
                    "__atomic_load" => AOp::Load,
                    "__atomic_add" => AOp::Add,
                    "__atomic_swap" => AOp::Swap,
                    _ => AOp::Cas,
                };
                let more = |i: usize| v.get(i).copied().unwrap_or(O::C(0));
                self.ins(I::Atomic(op, d, p, more(1), more(2)));
                int(O::V(d))
            }
            "__switch" => {
                let v = nums(self, 0)?;
                // Windows has functions of its own for that.
                if self.m.os != Os::Windows {
                    self.ins(I::Switch(v[0], v[1]));
                }
                return Ok(NOTHING);
            }
            // __clone(flags, stack, number, number)
            "__clone" => {
                let v = nums(self, 0)?;
                let d = self.v(T::I64);
                self.ins(I::Clone(d, v));
                int(O::V(d))
            }
            // __pthread(place for its id, code, argument): 0 if it started.
            "__pthread_self" => {
                let (f, d) = (self.ext("pthread_self", vec![], Some(T::I64)), self.v(T::I64));
                self.ins(I::Ext(Some(d), f, vec![]));
                int(O::V(d))
            }
            "__pthread" | "__pthread_detach" | "__pthread_key" | "__pthread_put" => {
                let v = nums(self, 0)?;
                let (f, v) = match name {
                    "__pthread" => (self.ext("pthread_create", vec![T::I64; 4], Some(T::I32)), vec![v[0], O::C(0), v[1], v[2]]),
                    "__pthread_key" => (self.ext("pthread_key_create", vec![T::I64; 2], Some(T::I32)), v),
                    "__pthread_put" => {
                        let key = self.cast(I64, I32, v[0], pos)?;
                        (self.ext("pthread_setspecific", vec![T::I32, T::I64], Some(T::I32)), vec![key, v[1]])
                    }
                    _ => (self.ext("pthread_detach", vec![T::I64], Some(T::I32)), v),
                };
                let d = self.v(T::I32);
                self.ins(I::Ext(Some(d), f, v));
                int(self.cast(I32, I64, O::V(d), pos)?)
            }
            "__size_of" => {
                let ty = self.ty(&targs[0])?;
                int(O::C(if ty == UNIT { 0 } else { self.t.layout(ty).size as i64 }))
            }
            // __number::<T>(n): whether T is a number of n bytes. __size_is::<T>(n).
            "__number" | "__size_is" => {
                let ty = self.ty(&targs[0])?;
                let is = ty != UNIT && O::C(self.t.layout(ty).size as i64) == self.index(e(0))?;
                Ok(Ex { ty: BOOL, v: Val::S(O::C((is && (name == "__size_is" || matches!(self.t.k(ty), Tk::Int(..) | Tk::Float(_)))) as i64)) })
            }
            // __show(mut text, x): adds x the way it looks inside a list.
            "__show" => {
                let p = self.place(e(0), true)?;
                let Loc::M(to) = p.loc else { return err(pos, "a text is needed") };
                let x = self.eval(e(1), None, None)?;
                self.fmt(to, x, true, pos)?;
                Ok(NOTHING)
            }
            // Whether its bytes are all there is to it.
            "__plain" => {
                let ty = self.ty(&targs[0])?;
                Ok(Ex { ty: BOOL, v: Val::S(O::C(self.t.layout(ty).copy as i64)) })
            }
            "__is_float" => {
                let ty = self.ty(&targs[0])?;
                Ok(Ex { ty: BOOL, v: Val::S(O::C(matches!(self.t.k(ty), Tk::Float(_)) as i64)) })
            }
            // What makes its bits a signed number in the same order, see `__flip`.
            "__flips" => {
                let ty = self.ty(&targs[0])?;
                int(O::C(match ty {
                    F32 | F64 => 2,
                    U32 | U64 => 1,
                    _ => 0,
                }))
            }
            // __addr(x): where the variable itself is, not a list's items.
            "__addr" => int(self.lent_value(e(0))?),
            // __write::<T>(p, value) and __read::<T>(p) move a T; `()` is nothing.
            "__write" => {
                let ty = self.ty(&targs[0])?;
                let p = self.index(e(0))?;
                let p = self.reg(T::I64, p);
                if ty == UNIT {
                    self.eval(e(1), Some(ty), None)?;
                } else {
                    self.into(e(1), ty, Addr::v(p))?;
                }
                Ok(NOTHING)
            }
            "__read" => {
                let ty = self.ty(&targs[0])?;
                let p = self.index(e(0))?;
                if ty == UNIT {
                    return Ok(NOTHING);
                }
                let p = self.reg(T::I64, p);
                let v = match self.load_ty(ty, Addr::v(p)) {
                    Val::M(a, _) => {
                        let out = dst.unwrap_or_else(|| self.slot(ty));
                        self.put(out, ty, Val::M(a, false));
                        Val::M(out, true)
                    }
                    v => v,
                };
                Ok(Ex { ty, v })
            }
            "__checked" => Ok(Ex { ty: BOOL, v: Val::S(O::C(self.check_memory as i64)) }),
            "__rt" => {
                let d = self.v(T::I64);
                self.ins(I::Rt(d));
                int(O::V(d))
            }
            // Ends the process, through C's exit when a C library is loaded.
            "__quit" => {
                let c = self.index(e(0))?;
                if self.m.libs.is_empty() {
                    let d = self.v(T::I64);
                    self.ins(I::Mov(d, O::C(0)));
                    self.system(vec![O::C(231), c]);
                    if self.m.kind == Kind::Bare || self.m.os != Os::Linux {
                        // Nobody promised that this ends anything.
                        let b = self.block();
                        self.term(Term::Jmp(b));
                        self.switch(b);
                        self.term(Term::Jmp(b));
                    }
                } else {
                    let id = self.ext("exit", vec![T::I32], None);
                    let c = self.cast(I64, I32, c, pos)?;
                    self.ins(I::Ext(None, id, vec![c]));
                }
                self.dead();
                Ok(Ex { ty: NEVER, v: Val::None })
            }
            // For u64. The last two are not for 0. Not for WebAssembly: __mul_high.
            "__mul_high" => {
                let v = nums(self, 0)?;
                Ok(Ex { ty: U64, v: Val::S(self.bin(Op::MulHi, T::I64, v[0], v[1])) })
            }
            "__low_zeros" | "__high_zeros" => {
                let v = nums(self, 0)?;
                int(self.bin(if name == "__low_zeros" { Op::Low0 } else { Op::High0 }, T::I64, v[0], O::C(0)))
            }
            // `__if(yes, n)`: n or 0, without a jump, for what the CPU cannot guess.
            "__if" => {
                let yes = self.eval(e(0), None, None)?;
                self.same(BOOL, yes.ty, e(0).pos)?;
                let Val::S(yes) = yes.v else { unreachable!() };
                let (c, z, n) = (self.reg(T::I8, yes), self.v(T::I64), self.index(e(1))?);
                self.ins(I::Cast(z, c, false));
                let mask = self.bin(Op::Sub, T::I64, O::C(0), O::V(z));
                int(self.bin(Op::Pick, T::I64, n, mask))
            }
            // Same bits, other kind: f64 <-> i64, f32 <-> i32.
            "__bits" => {
                let (ty, o) = self.scalar(e(0), None)?;
                let (to, tt, ft) = match ty {
                    F64 => (I64, T::I64, T::F64),
                    F32 => (I32, T::I32, T::F32),
                    I32 => (F32, T::F32, T::I32),
                    _ => (F64, T::F64, T::I64),
                };
                let (r, d) = (self.reg(ft, o), self.v(tt));
                self.ins(I::Bits(d, r));
                Ok(Ex { ty: to, v: Val::S(O::V(d)) })
            }
            "__sqrt" | "__floor" | "__ceil" | "__trunc" | "__fabs" => {
                if let Some(Tk::Lanes(..)) = self.peek(e(0)).map(|t| self.t.k(t)) {
                    return self.lanes_math(name, e(0));
                }
                let (ty, o) = self.scalar(e(0), want)?;
                if !matches!(self.t.k(ty), Tk::Float(_)) {
                    return err(pos, format!("expected f32 or f64, found {}", self.t.name(ty)));
                }
                let f = match name {
                    "__sqrt" => FUn::Sqrt,
                    "__floor" => FUn::Floor,
                    "__ceil" => FUn::Ceil,
                    "__trunc" => FUn::Trunc,
                    _ => FUn::Abs,
                };
                let t = self.t.scalar(ty).unwrap();
                let (r, d) = (self.reg(t, o), self.v(t));
                self.ins(I::FUn(f, d, r));
                Ok(Ex { ty, v: Val::S(O::V(d)) })
            }
            "__hash" => {
                let seed = self.index(e(1))?;
                let ex = self.eval(e(0), None, None)?;
                int(self.hash(ex, seed, pos)?)
            }
            _ => self.lanes_call(name, args, pos)?.map_or_else(|| err(pos, format!("unknown intrinsic {name}")), Ok),
        }
    }
}
